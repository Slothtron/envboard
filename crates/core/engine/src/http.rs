//! HTTP/1.x 的最小转发模型。
//!
//! * 请求体有界缓冲（上限 \`MAX_BODY_BYTES\`）；响应不超过缓冲预算时整体缓冲，
//!   超过预算（或已知 Content-Length 超预算）转为流式转发。流式响应解码 chunked
//!   后以 Connection: close 定界，绝不把未知长度的正文假装成有 Content-Length。
//! * 上游连接一问一答（本实现不向上游复用连接）：规则与名单可热改，复用连接
//!   会把"上一条请求的策略"带进下一条；单机调试代理里握手成本可接受。
//! * WebSocket/Upgrade 走**透传旁路**：101 之后没有 HTTP 语义可言，缓冲只会把
//!   连接憋死，于是两侧裸字节互抄直到断开。
//!
//! 响应头与响应体的每次上游读取都有空闲超时；流式正文不设总时长上限，避免
//! 合法的 SSE / 长下载被总超时误杀。超时后关闭连接，不能继续拼响应。

use std::io;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::time::timeout;

use crate::text::parse_ip_literal;

/// 请求/响应头部（含起始行）的字节上限；超过即 431/502。
pub const MAX_HEAD_BYTES: usize = 64 * 1024;
/// 缓冲体上限（M-P3 把它做成可配置的 max_buffered_body，先取 8 MiB）。
pub const MAX_BODY_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct Message {
    /// 起始行：请求 "METHOD target VERSION"，响应 "VERSION STATUS REASON"。
    pub first: String,
    /// header 名已小写；值保留原样。
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Message {
    pub fn method(&self) -> Option<&str> {
        self.first.split(' ').next()
    }
    pub fn uri(&self) -> Option<&str> {
        self.first.split(' ').nth(1)
    }
    pub fn status(&self) -> Option<u16> {
        self.first
            .split(' ')
            .nth(1)
            .and_then(|code| code.parse::<u16>().ok())
    }
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
    pub fn is_upgrade_request(&self) -> bool {
        self.header("upgrade").is_some()
            && self
                .header("connection")
                .is_some_and(|value| value.to_ascii_lowercase().contains("upgrade"))
    }
}

#[derive(Debug)]
pub enum HttpError {
    BadHead(String),
    HeadTooBig,
    BodyTooBig,
    BadBody(String),
    ReadTimedOut(String),
    Io(String),
}

impl HttpError {
    pub fn status(&self) -> u16 {
        match self {
            HttpError::HeadTooBig => 431,
            HttpError::BodyTooBig => 413,
            HttpError::BadHead(_) | HttpError::BadBody(_) => 400,
            HttpError::ReadTimedOut(_) | HttpError::Io(_) => 502,
        }
    }
    pub fn reason(&self) -> String {
        match self {
            HttpError::BadHead(detail) => format!("malformed HTTP head: {detail}"),
            HttpError::HeadTooBig => format!("HTTP head exceeds {MAX_HEAD_BYTES} bytes"),
            HttpError::BodyTooBig => format!("HTTP body exceeds {MAX_BODY_BYTES} bytes"),
            HttpError::BadBody(detail) => format!("malformed HTTP body: {detail}"),
            HttpError::ReadTimedOut(detail) => format!("HTTP read timed out: {detail}"),
            HttpError::Io(detail) => detail.clone(),
        }
    }
}

impl From<io::Error> for HttpError {
    fn from(error: io::Error) -> Self {
        HttpError::Io(error.to_string())
    }
}

/// 从头部字节（不含结尾空行）解析起始行与头部。
pub fn parse_head(raw: &[u8]) -> Result<Message, HttpError> {
    let mut lines = raw.split(|b| *b == b'\n');
    let first_line = lines.next().unwrap_or_default();
    let first = String::from_utf8_lossy(trim_crlf(first_line))
        .trim()
        .to_string();
    if first.is_empty() {
        return Err(HttpError::BadHead("empty request/status line".to_string()));
    }
    let mut headers: Vec<(String, String)> = Vec::new();
    for line in lines {
        let line = trim_crlf(line);
        if line.is_empty() {
            continue;
        }
        let text = String::from_utf8_lossy(line).into_owned();
        if text.starts_with([' ', '\t']) {
            // RFC 7230 的 obs-fold（续行）：拼回上一条，不发明新条目。
            let Some((_, value)) = headers.last_mut() else {
                return Err(HttpError::BadHead("obs-fold before any header".to_string()));
            };
            value.push(' ');
            value.push_str(text.trim());
            continue;
        }
        let Some((name, value)) = text.split_once(':') else {
            return Err(HttpError::BadHead(format!(
                "header line without colon: {text:?}"
            )));
        };
        headers.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
    }
    Ok(Message {
        first,
        headers,
        body: Vec::new(),
    })
}

/// 判断头字节是否已含终止边界；返回"去掉边界后的头部内容"。
fn strip_boundary(raw: &[u8]) -> Option<(&[u8], bool)> {
    let n = raw.len();
    if n >= 4 && raw.ends_with(b"\r\n\r\n") {
        Some((&raw[..n - 4], true))
    } else if n >= 2 && raw.ends_with(b"\n\n") {
        Some((&raw[..n - 2], true))
    } else {
        Some((raw, false))
    }
}

/// BufReader 路径的头部读取（内部请求、上游响应 —— HTTP 帧内多读无害）。
/// Ok(None) = 对端在起始行之前干净断开。
pub async fn read_head<R: AsyncReadExt + Unpin>(
    reader: &mut BufReader<R>,
) -> Result<Option<Message>, HttpError> {
    let mut raw: Vec<u8> = Vec::new();
    loop {
        let Some(()) = read_line(reader, &mut raw).await? else {
            if raw.is_empty() {
                return Ok(None);
            }
            return Err(HttpError::BadHead("head ended by EOF".to_string()));
        };
        if let Some((head, done)) = strip_boundary(&raw)
            && done
        {
            return Ok(Some(parse_head(head)?));
        }
    }
}

/// CONNECT 前的专用读法：逐字节读到终止边界，**绝不多吃一个字节** ——
/// 客户端发完 CONNECT 就有权立刻开始 TLS，多吞一条握手记录握手就废了。
/// 返回头部与"边界之后已经到达的字节"恒为空的保证：调用方可直接把 socket
/// 交给 TLS 层。
pub async fn read_head_exactly<R: AsyncReadExt + Unpin>(
    reader: &mut R,
) -> Result<Option<Message>, HttpError> {
    let mut raw: Vec<u8> = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        let read = reader
            .read(&mut byte)
            .await
            .map_err(|e| HttpError::Io(e.to_string()))?;
        if read == 0 {
            if raw.is_empty() {
                return Ok(None);
            }
            return Err(HttpError::BadHead("head ended by EOF".to_string()));
        }
        raw.push(byte[0]);
        if raw.len() > MAX_HEAD_BYTES {
            return Err(HttpError::HeadTooBig);
        }
        if let Some((head, done)) = strip_boundary(&raw)
            && done
        {
            return Ok(Some(parse_head(head)?));
        }
    }
}

async fn read_line<R: AsyncReadExt + Unpin>(
    reader: &mut BufReader<R>,
    buf: &mut Vec<u8>,
) -> Result<Option<()>, HttpError> {
    loop {
        // fill_buf 的借用必须先落地为自有数据再 consume（同一 reader 不能双可变借用）。
        let peeked = reader
            .fill_buf()
            .await
            .map_err(|e| HttpError::Io(e.to_string()))?;
        if peeked.is_empty() {
            return Ok(None);
        }
        let newline = peeked.iter().position(|b| *b == b'\n');
        let take = newline.map_or(peeked.len(), |index| index + 1);
        let chunk = peeked[..take].to_vec();
        reader.consume(take);
        buf.extend_from_slice(&chunk);
        if buf.len() > MAX_HEAD_BYTES {
            return Err(HttpError::HeadTooBig);
        }
        if newline.is_some() {
            return Ok(Some(()));
        }
    }
}

fn trim_crlf(line: &[u8]) -> &[u8] {
    let mut end = line.len();
    while end > 0 && matches!(line[end - 1], b'\n' | b'\r') {
        end -= 1;
    }
    &line[..end]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Framing {
    Empty,
    Length(u64),
    Chunked,
    UntilClose,
}

/// 请求体分帧判定。
pub fn request_framing(method: &str, message: &Message) -> Result<Framing, HttpError> {
    let cl = message.header("content-length");
    let te = message.header("transfer-encoding");
    if let (Some(cl), Some(te)) = (cl, te)
        && te.to_ascii_lowercase().contains("chunked")
        && !cl.trim().eq("0")
    {
        return Err(HttpError::BadHead(
            "both Content-Length and Transfer-Encoding: chunked".to_string(),
        ));
    }
    if te.is_some_and(|value| value.to_ascii_lowercase().contains("chunked")) {
        return Ok(Framing::Chunked);
    }
    if let Some(value) = cl {
        let length: u64 = value
            .trim()
            .parse()
            .map_err(|_| HttpError::BadHead(format!("bad Content-Length: {value:?}")))?;
        return Ok(if length == 0 {
            Framing::Empty
        } else {
            Framing::Length(length)
        });
    }
    if method == "CONNECT" {
        return Ok(Framing::Empty);
    }
    Ok(Framing::Empty)
}

/// 响应体分帧。
pub fn response_framing(request_method: &str, status: u16, message: &Message) -> Framing {
    if request_method == "HEAD" || (100..200).contains(&status) || matches!(status, 204 | 304) {
        return Framing::Empty;
    }
    if status == 101 || message.is_upgrade_request() {
        return Framing::Empty;
    }
    let te = message.header("transfer-encoding");
    if te.is_some_and(|value| value.to_ascii_lowercase().contains("chunked")) {
        return Framing::Chunked;
    }
    if let Some(value) = message.header("content-length") {
        let Ok(length) = value.trim().parse::<u64>() else {
            return Framing::UntilClose;
        };
        return if length == 0 {
            Framing::Empty
        } else {
            Framing::Length(length)
        };
    }
    Framing::UntilClose
}

/// 读体（含 chunked 解码）；reader 正指向体。max_bytes 来自环境快照
/// （CompiledConfig.max_buffered_body），超限即 BodyTooBig —— 不是静默截断。
pub async fn read_body<R: AsyncReadExt + Unpin>(
    reader: &mut BufReader<R>,
    framing: Framing,
    max_bytes: usize,
) -> Result<Vec<u8>, HttpError> {
    let mut body = Vec::new();
    match framing {
        Framing::Empty => {}
        Framing::Length(length) => {
            if length > max_bytes as u64 {
                return Err(HttpError::BodyTooBig);
            }
            body.resize(length as usize, 0);
            reader.read_exact(&mut body).await.map_err(|e| {
                HttpError::BadBody(format!("connection ended inside the body: {e}"))
            })?;
        }
        Framing::Chunked => loop {
            let mut line = Vec::new();
            let Some(()) = read_line(reader, &mut line).await? else {
                return Err(HttpError::BadBody("chunk header missing".to_string()));
            };
            let text = String::from_utf8_lossy(trim_crlf(&line)).into_owned();
            let size_text = text
                .split(';')
                .next()
                .and_then(|value| value.split_whitespace().next())
                .unwrap_or("");
            let size = u64::from_str_radix(size_text, 16)
                .map_err(|_| HttpError::BadBody(format!("bad chunk size: {size_text:?}")))?;
            if size == 0 {
                // trailer：读到空行为止，内容丢弃（转发统一改写 Content-Length）。
                loop {
                    let mut line = Vec::new();
                    let Some(()) = read_line(reader, &mut line).await? else {
                        break;
                    };
                    if trim_crlf(&line).is_empty() {
                        break;
                    }
                }
                break;
            }
            if (body.len() as u64) + size > max_bytes as u64 {
                return Err(HttpError::BodyTooBig);
            }
            let mut chunk = vec![0u8; size as usize];
            reader
                .read_exact(&mut chunk)
                .await
                .map_err(|e| HttpError::BadBody(format!("truncated chunk: {e}")))?;
            body.append(&mut chunk);
            let mut crlf = [0u8; 2];
            reader
                .read_exact(&mut crlf)
                .await
                .map_err(|e| HttpError::BadBody(format!("chunk not followed by CRLF: {e}")))?;
            if crlf != *b"\r\n" {
                return Err(HttpError::BadBody("chunk not followed by CRLF".to_string()));
            }
        },
        Framing::UntilClose => {
            let mut buf = [0u8; 64 * 1024];
            loop {
                let read = reader
                    .read(&mut buf)
                    .await
                    .map_err(|e| HttpError::Io(e.to_string()))?;
                if read == 0 {
                    break;
                }
                if (body.len() + read) > max_bytes {
                    return Err(HttpError::BodyTooBig);
                }
                body.extend_from_slice(&buf[..read]);
            }
        }
    }
    Ok(body)
}

/// 响应头与正文读取的空闲预算。每读到字节就重新计时；不是总时长预算。
#[derive(Debug, Clone, Copy)]
pub struct ResponseTimeouts {
    pub head: Duration,
    pub body_idle: Duration,
}

/// 转发结果：完整字节数来自实际收发，预览与正文存储均有界。
#[derive(Debug)]
pub struct ForwardedBody {
    pub bytes: u64,
    pub preview: Vec<u8>,
    /// 实际正文是否超过了正文预览上限（不是是否超过流式阈值）。
    pub truncated: bool,
    /// 正文以关闭定界，写出后不能继续在这条连接上等下一个请求。
    pub connection_close: bool,
}

/// 响应转发的全部策略参数（避免七零八落的位置参数，也让两种流量共用一套值）。
#[derive(Debug, Clone, Copy)]
pub struct ResponseLimits {
    /// 缓冲 / 流式切换阈值；来自 CompiledConfig.max_buffered_body。
    pub max_buffered_body: usize,
    /// 抓包预览上限；与缓冲阈值相互独立。
    pub preview_limit: usize,
    pub timeouts: ResponseTimeouts,
}

enum BodyReader<'a, R: AsyncReadExt + Unpin> {
    Length {
        reader: &'a mut BufReader<R>,
        remaining: u64,
    },
    Close(&'a mut BufReader<R>),
    Chunked {
        reader: &'a mut BufReader<R>,
        state: ChunkState,
    },
    Empty,
}

enum ChunkState {
    Size,
    Data(u64),
    DataCrlf([u8; 2], usize),
    Trailers,
    Done,
}

impl<R: AsyncReadExt + Unpin> BodyReader<'_, R> {
    fn new(reader: &mut BufReader<R>, framing: Framing) -> BodyReader<'_, R> {
        match framing {
            Framing::Length(remaining) => BodyReader::Length { reader, remaining },
            Framing::UntilClose => BodyReader::Close(reader),
            Framing::Chunked => BodyReader::Chunked {
                reader,
                state: ChunkState::Size,
            },
            Framing::Empty => BodyReader::Empty,
        }
    }

    /// 返回解码后的至多 buf.len() 字节。chunk 数据按固定窗口读取，超大 chunk
    /// 也不会触发一次性分配。每次 read / chunk 元数据读取分别受 idle 超时约束。
    async fn read_some(
        &mut self,
        buf: &mut [u8],
        idle: Duration,
    ) -> Result<Option<usize>, HttpError> {
        match self {
            Self::Empty => Ok(None),
            Self::Length { reader, remaining } => {
                if *remaining == 0 {
                    return Ok(None);
                }
                let want = (*remaining).min(buf.len() as u64) as usize;
                let read = read_idle(reader, &mut buf[..want], idle, "body").await?;
                if read == 0 {
                    return Err(HttpError::BadBody(
                        "connection ended inside Content-Length body".to_string(),
                    ));
                }
                *remaining -= read as u64;
                Ok(Some(read))
            }
            Self::Close(reader) => {
                let read = read_idle(reader, buf, idle, "body").await?;
                Ok((read != 0).then_some(read))
            }
            Self::Chunked { reader, state } => loop {
                match state {
                    ChunkState::Size => {
                        let size = read_chunk_size(reader, idle).await?;
                        *state = if size == 0 {
                            ChunkState::Trailers
                        } else {
                            ChunkState::Data(size)
                        };
                    }
                    ChunkState::Data(remaining) => {
                        if *remaining == 0 {
                            *state = ChunkState::DataCrlf([0; 2], 0);
                            continue;
                        }
                        let want = (*remaining).min(buf.len() as u64) as usize;
                        let read = read_idle(reader, &mut buf[..want], idle, "chunk").await?;
                        if read == 0 {
                            return Err(HttpError::BadBody("truncated chunk".to_string()));
                        }
                        *remaining -= read as u64;
                        return Ok(Some(read));
                    }
                    ChunkState::DataCrlf(crlf, filled) => {
                        while *filled < 2 {
                            let read =
                                read_idle(reader, &mut crlf[*filled..], idle, "chunk terminator")
                                    .await?;
                            if read == 0 {
                                return Err(HttpError::BadBody(
                                    "chunk not followed by CRLF".to_string(),
                                ));
                            }
                            *filled += read;
                        }
                        if *crlf != *b"\r\n" {
                            return Err(HttpError::BadBody(
                                "chunk not followed by CRLF".to_string(),
                            ));
                        }
                        *state = ChunkState::Size;
                    }
                    ChunkState::Trailers => {
                        let mut line = Vec::new();
                        let Some(()) = read_idle_line(reader, &mut line, idle).await? else {
                            *state = ChunkState::Done;
                            continue;
                        };
                        if trim_crlf(&line).is_empty() {
                            *state = ChunkState::Done;
                        }
                    }
                    ChunkState::Done => return Ok(None),
                }
            },
        }
    }
}

async fn read_idle<R: AsyncReadExt + Unpin>(
    reader: &mut R,
    buf: &mut [u8],
    idle: Duration,
    part: &str,
) -> Result<usize, HttpError> {
    timeout(idle, reader.read(buf))
        .await
        .map_err(|_| HttpError::ReadTimedOut(format!("{part} idle limit exceeded")))?
        .map_err(|error| HttpError::Io(error.to_string()))
}

async fn read_idle_line<R: AsyncReadExt + Unpin>(
    reader: &mut BufReader<R>,
    line: &mut Vec<u8>,
    idle: Duration,
) -> Result<Option<()>, HttpError> {
    timeout(idle, read_line(reader, line))
        .await
        .map_err(|_| HttpError::ReadTimedOut("body framing idle limit exceeded".to_string()))?
}

async fn read_chunk_size<R: AsyncReadExt + Unpin>(
    reader: &mut BufReader<R>,
    idle: Duration,
) -> Result<u64, HttpError> {
    let mut line = Vec::new();
    let Some(()) = read_idle_line(reader, &mut line, idle).await? else {
        return Err(HttpError::BadBody("chunk header missing".to_string()));
    };
    let text = String::from_utf8_lossy(trim_crlf(&line));
    let size_text = text
        .split(';')
        .next()
        .and_then(|value| value.split_whitespace().next())
        .unwrap_or("");
    u64::from_str_radix(size_text, 16)
        .map_err(|_| HttpError::BadBody(format!("bad chunk size: {size_text:?}")))
}

async fn write_response_head<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    status: u16,
    headers: &[(String, String)],
    framing: Framing,
    idle: Duration,
) -> Result<(), HttpError> {
    let mut head = format!(
        "HTTP/1.1 {status} {}\r\n",
        super::engine::reason_for_status(status)
    );
    for (name, value) in headers {
        if name == "content-length" || name == "transfer-encoding" || name == "connection" {
            continue;
        }
        head.push_str(&format!("{}: {value}\r\n", canonical_header_name(name)));
    }
    match framing {
        Framing::Length(length) if !(100..200).contains(&status) => {
            head.push_str(&format!("Content-Length: {length}\r\n"));
        }
        Framing::Length(_) | Framing::Empty => {}
        Framing::Chunked | Framing::UntilClose => {
            head.push_str("Connection: close\r\n");
        }
    }
    head.push_str("\r\n");
    timeout(idle, writer.write_all(head.as_bytes()))
        .await
        .map_err(|_| HttpError::ReadTimedOut("client head write stalled".to_string()))??;
    timeout(idle, writer.flush())
        .await
        .map_err(|_| HttpError::ReadTimedOut("client head flush stalled".to_string()))??;
    Ok(())
}

/// 上游响应头读取：整段头共用一个空闲预算，起始行前干净 EOF 返回 None。
pub async fn read_response_head<R: AsyncReadExt + Unpin>(
    reader: &mut BufReader<R>,
    idle: Duration,
) -> Result<Option<Message>, HttpError> {
    timeout(idle, read_head(reader))
        .await
        .map_err(|_| HttpError::ReadTimedOut("response head idle limit exceeded".to_string()))?
}

/// 统一响应转发：小响应缓冲并改成 Content-Length；大响应边读边写。
/// `limits.preview_limit` 同时限制流式路径的额外内存，与正文缓冲预算无关。
/// 返回的 bytes 始终是真实正文长度，不能用 preview.len() 代替。
pub async fn forward_response<R, W>(
    reader: &mut BufReader<R>,
    writer: &mut W,
    method: &str,
    status: u16,
    response: &Message,
    limits: ResponseLimits,
) -> Result<ForwardedBody, HttpError>
where
    R: AsyncReadExt + Unpin,
    W: AsyncWriteExt + Unpin,
{
    let ResponseLimits {
        max_buffered_body,
        preview_limit,
        timeouts,
    } = limits;
    let framing = response_framing(method, status, response);
    let headers = forward_response_headers(response);
    let known_length = match framing {
        Framing::Length(length) => Some(length),
        _ => None,
    };
    if framing == Framing::Empty {
        write_message(
            writer,
            &format!(
                "HTTP/1.1 {status} {}",
                super::engine::reason_for_status(status)
            ),
            &headers,
            &[],
            false,
        )
        .await?;
        return Ok(ForwardedBody {
            bytes: 0,
            preview: Vec::new(),
            truncated: false,
            connection_close: false,
        });
    }

    // 已知的大 Content-Length 不必先吃满阈值再决定：直接流式，阈值内存也不占。
    let force_stream = known_length.is_some_and(|length| length > max_buffered_body as u64);
    if force_stream {
        write_response_head(writer, status, &headers, framing, timeouts.body_idle).await?;
        return stream_body(reader, writer, framing, preview_limit, timeouts.body_idle).await;
    }

    let mut body = BodyReader::new(reader, framing);
    let mut buffered = Vec::new();
    let mut buf = [0u8; 64 * 1024];
    let mut streamed = false;
    let mut total = 0u64;
    loop {
        let Some(read) = body.read_some(&mut buf, timeouts.body_idle).await? else {
            break;
        };
        total += read as u64;
        buffered.extend_from_slice(&buf[..read]);
        if buffered.len() > max_buffered_body {
            streamed = true;
            break;
        }
    }
    if !streamed {
        write_message(
            writer,
            &format!(
                "HTTP/1.1 {status} {}",
                super::engine::reason_for_status(status)
            ),
            &headers,
            &buffered,
            true,
        )
        .await?;
        let truncated = buffered.len() > preview_limit;
        let preview = buffered[..buffered.len().min(preview_limit)].to_vec();
        return Ok(ForwardedBody {
            bytes: total,
            preview,
            truncated,
            connection_close: false,
        });
    }

    // 已收的阈值前缀先发出去，再从当前 chunk 接着读。CL 已知时仍用原长度；
    // chunked / close-delimited 无法预知总长，必须关闭定界。
    write_response_head(writer, status, &headers, framing, timeouts.body_idle).await?;
    timeout(timeouts.body_idle, writer.write_all(&buffered))
        .await
        .map_err(|_| HttpError::ReadTimedOut("client body write stalled".to_string()))??;
    timeout(timeouts.body_idle, writer.flush())
        .await
        .map_err(|_| HttpError::ReadTimedOut("client body flush stalled".to_string()))??;
    let mut preview = buffered[..buffered.len().min(preview_limit)].to_vec();
    let mut truncated = buffered.len() > preview_limit;
    loop {
        let Some(read) = body.read_some(&mut buf, timeouts.body_idle).await? else {
            break;
        };
        total += read as u64;
        if preview.len() < preview_limit {
            let take = (preview_limit - preview.len()).min(read);
            preview.extend_from_slice(&buf[..take]);
        } else if read > 0 {
            truncated = true;
        }
        timeout(timeouts.body_idle, writer.write_all(&buf[..read]))
            .await
            .map_err(|_| HttpError::ReadTimedOut("client body write stalled".to_string()))??;
        timeout(timeouts.body_idle, writer.flush())
            .await
            .map_err(|_| HttpError::ReadTimedOut("client body flush stalled".to_string()))??;
    }
    Ok(ForwardedBody {
        bytes: total,
        preview,
        truncated,
        connection_close: matches!(framing, Framing::Chunked | Framing::UntilClose),
    })
}

async fn stream_body<R, W>(
    reader: &mut BufReader<R>,
    writer: &mut W,
    framing: Framing,
    preview_limit: usize,
    idle: Duration,
) -> Result<ForwardedBody, HttpError>
where
    R: AsyncReadExt + Unpin,
    W: AsyncWriteExt + Unpin,
{
    let mut body = BodyReader::new(reader, framing);
    let mut preview = Vec::new();
    let mut total = 0u64;
    let mut buf = [0u8; 64 * 1024];
    loop {
        let Some(read) = body.read_some(&mut buf, idle).await? else {
            break;
        };
        total += read as u64;
        if preview.len() < preview_limit {
            let take = (preview_limit - preview.len()).min(read);
            preview.extend_from_slice(&buf[..take]);
        }
        timeout(idle, writer.write_all(&buf[..read]))
            .await
            .map_err(|_| HttpError::ReadTimedOut("client body write stalled".to_string()))??;
        timeout(idle, writer.flush())
            .await
            .map_err(|_| HttpError::ReadTimedOut("client body flush stalled".to_string()))??;
    }
    let truncated = total > preview.len() as u64;
    Ok(ForwardedBody {
        bytes: total,
        preview,
        truncated,
        connection_close: matches!(framing, Framing::Chunked | Framing::UntilClose),
    })
}

/// 渲染并写出缓冲体（体一律 Content-Length；chunked 只可能来自对端，不来自我们）。
pub async fn write_message<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    first: &str,
    headers: &[(String, String)],
    body: &[u8],
    with_body_len: bool,
) -> Result<(), HttpError> {
    let mut head = format!("{first}\r\n");
    for (name, value) in headers {
        if name == "content-length" || name == "transfer-encoding" {
            continue;
        }
        head.push_str(&format!("{}: {value}\r\n", canonical_header_name(name)));
    }
    if with_body_len {
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");
    writer.write_all(head.as_bytes()).await?;
    if !body.is_empty() {
        writer.write_all(body).await?;
    }
    writer.flush().await?;
    Ok(())
}

/// 把头名还原成常见大小写习惯（转发不改语义，只照顾人眼与旧服务器）。
fn canonical_header_name(lower: &str) -> String {
    const TABLE: &[(&str, &str)] = &[
        ("content-length", "Content-Length"),
        ("content-type", "Content-Type"),
        ("host", "Host"),
        ("user-agent", "User-Agent"),
        ("accept", "Accept"),
        ("accept-encoding", "Accept-Encoding"),
        ("connection", "Connection"),
        ("authorization", "Authorization"),
        ("cookie", "Cookie"),
    ];
    if let Some((_, name)) = TABLE.iter().find(|(key, _)| *key == lower) {
        return (*name).to_string();
    }
    let mut chars: Vec<char> = lower.chars().collect();
    if let Some(first) = chars.first_mut() {
        *first = first.to_ascii_uppercase();
    }
    String::from_iter(chars)
}

/// 转发请求时的头过滤。保留 upgrade 链（101 要透传），丢掉代理层头与分帧头。
pub fn forward_request_headers(message: &Message) -> Vec<(String, String)> {
    const DROP: &[&str] = &[
        "proxy-authorization",
        "proxy-connection",
        "te",
        "trailer",
        "transfer-encoding",
    ];
    let keep_connection = message.is_upgrade_request();
    let mut headers: Vec<(String, String)> = message
        .headers
        .iter()
        .filter(|(name, _)| {
            !DROP.contains(&name.as_str()) && (keep_connection || name != "connection")
        })
        .cloned()
        .collect();
    if !keep_connection {
        headers.retain(|(name, _)| name != "keep-alive");
    }
    headers
}

pub fn forward_response_headers(message: &Message) -> Vec<(String, String)> {
    const DROP: &[&str] = &[
        "connection",
        "keep-alive",
        "proxy-authenticate",
        "te",
        "trailer",
        "transfer-encoding",
    ];
    let mut headers: Vec<(String, String)> = message
        .headers
        .iter()
        .filter(|(name, _)| !DROP.contains(&name.as_str()))
        .cloned()
        .collect();
    if message.status() != Some(101) {
        headers.retain(|(name, _)| name != "upgrade");
    }
    headers
}

/// `"http://host[:port]/path"` → (host, port(默认 80), origin-form 路径)。
/// 只认 http scheme：https 的绝对形式不接受（该走 CONNECT），与 v2 一致。
pub fn parse_absolute_http_uri(uri: &str) -> Option<(String, u16, String)> {
    let rest = uri.strip_prefix("http://")?;
    let (authority, path) = match rest.find('/') {
        Some(index) => (&rest[..index], &rest[index..]),
        None => (rest, "/"),
    };
    let (host, port) = split_authority(authority, 80)?;
    Some((host, port, path.to_string()))
}

/// `"host:port"` / `"[v6]:port"` / `"host"`（取默认端口）。
pub fn split_authority(authority: &str, default_port: u16) -> Option<(String, u16)> {
    let authority = authority.trim_end_matches(':');
    if let Some(rest) = authority.strip_prefix('[') {
        let (host, tail) = rest.split_once(']')?;
        if host.is_empty() {
            return None;
        }
        let port = match tail {
            "" => default_port,
            _ => tail.strip_prefix(':')?.parse().ok()?,
        };
        return Some((host.to_string(), port));
    }
    if parse_ip_literal(authority).is_some() {
        return Some((authority.to_string(), default_port));
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (host, port.parse::<u16>().ok()?),
        None => (authority, default_port),
    };
    if host.is_empty() || port == 0 {
        return None;
    }
    Some((host.to_string(), port))
}

/// 抓包记录用：把请求目标拆成 (纯 path, query)。query 不含前导 `?`，无 query 为 ""。
///
/// 用 `http::Uri` 解析（origin-form `/x?q=1` 与 absolute-form `http://h/x?q=1` 都支持），
/// 比手写 `split_once('?')` 稳：问号在 path 里的转义、`#fragment` 等交给标准解析器。
/// 解析失败（畸形目标）降级为原样 path + 空 query，保持既有宽松行为，不 panic。
pub fn split_request_target(target: &str) -> (String, String) {
    match target.parse::<::http::Uri>() {
        Ok(uri) => (
            uri.path().to_string(),
            uri.query().unwrap_or("").to_string(),
        ),
        Err(_) => (target.to_string(), String::new()),
    }
}

/// 101 之后的裸字节透传：先冲掉 BufReader 里已到达的字节，再双向互抄。
pub async fn tunnel<CL, UL>(
    client_reader: &mut BufReader<CL>,
    client_writer: &mut CL,
    upstream: &mut UL,
) -> io::Result<()>
where
    CL: AsyncReadExt + AsyncWriteExt + Unpin,
    UL: AsyncReadExt + AsyncWriteExt + Unpin,
{
    let pending = client_reader.buffer().to_vec();
    if !pending.is_empty() && upstream.write_all(&pending).await.is_err() {
        return Ok(());
    }
    let _ = tokio::io::copy_bidirectional(client_writer, upstream).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use tokio::io::BufReader as TokioBufReader;

    fn msg(first: &str, headers: &[(&str, &str)]) -> Message {
        Message {
            first: first.to_string(),
            headers: headers
                .iter()
                .map(|(k, v)| (k.to_string().to_ascii_lowercase(), v.to_string()))
                .collect(),
            body: Vec::new(),
        }
    }

    #[test]
    fn split_request_target_splits_path_and_query() {
        // origin-form，带 / 不带 query
        assert_eq!(split_request_target("/x"), ("/x".into(), "".into()));
        assert_eq!(split_request_target("/x?q=1"), ("/x".into(), "q=1".into()));
        assert_eq!(
            split_request_target("/x?a=1&b=2"),
            ("/x".into(), "a=1&b=2".into())
        );
        // absolute-form：Uri 直接给出 path 与 query
        assert_eq!(
            split_request_target("http://svc.test/x?q=1"),
            ("/x".into(), "q=1".into())
        );
        // 值里含转义的 '?' 仍按第一个 ? 拆（Uri 的标准行为）
        assert_eq!(
            split_request_target("/x?next=%2Fa%3Fb%3D1"),
            ("/x".into(), "next=%2Fa%3Fb%3D1".into())
        );
        // 畸形目标：解析失败降级为原样 path + 空 query，不 panic
        assert_eq!(split_request_target("/x y"), ("/x y".into(), "".into()));
    }

    #[tokio::test]
    async fn head_and_body_round_trip() {
        let raw =
            b"GET http://svc.test/a?x=1 HTTP/1.1\r\nHost: svc.test\r\nContent-Length: 2\r\n\r\nhi";
        let mut reader = TokioBufReader::new(Cursor::new(&raw[..]));
        let mut message = read_head(&mut reader).await.unwrap().unwrap();
        let framing = request_framing("GET", &message).unwrap();
        assert_eq!(framing, Framing::Length(2));
        message.body = read_body(&mut reader, framing, MAX_BODY_BYTES)
            .await
            .unwrap();
        assert_eq!(message.body, b"hi");
        assert_eq!(message.first, "GET http://svc.test/a?x=1 HTTP/1.1");
        assert_eq!(message.header("host"), Some("svc.test"));
    }

    #[tokio::test]
    async fn exact_reader_stops_at_the_boundary() {
        // 逐字节读法：读到边界即停，后面的字节一个都不许动。
        let mut raw = b"CONNECT a.test:443 HTTP/1.1\r\nHost: a.test\r\n\r\n".to_vec();
        raw.extend_from_slice(&[0x16, 0x03, 0x01]); // 紧随 CONNECT 的 TLS record 开头
        let cursor = Cursor::new(&raw[..]);
        tokio::pin!(cursor);
        let message = read_head_exactly(&mut cursor).await.unwrap().unwrap();
        assert_eq!(message.first, "CONNECT a.test:443 HTTP/1.1");
        let mut rest = Vec::new();
        cursor.read_to_end(&mut rest).await.unwrap();
        assert_eq!(rest, vec![0x16, 0x03, 0x01]);
    }

    #[tokio::test]
    async fn chunked_body_is_decoded_and_trailers_dropped() {
        let raw = b"POST /x HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\nX-Trail: 1\r\n\r\n";
        let mut reader = TokioBufReader::new(Cursor::new(&raw[..]));
        let message = read_head(&mut reader).await.unwrap().unwrap();
        let framing = request_framing("POST", &message).unwrap();
        assert_eq!(framing, Framing::Chunked);
        let body = read_body(&mut reader, framing, MAX_BODY_BYTES)
            .await
            .unwrap();
        assert_eq!(body, b"abcde");
    }

    #[tokio::test]
    async fn oversized_head_is_loud() {
        let mut raw = b"GET / HTTP/1.1\r\nX: ".to_vec();
        raw.extend_from_slice(&vec![b'a'; MAX_HEAD_BYTES]);
        let mut reader = TokioBufReader::new(Cursor::new(raw));
        let error = read_head(&mut reader).await.unwrap_err();
        assert_eq!(error.status(), 431);
    }

    #[test]
    fn absolute_uri_and_authority_forms() {
        assert_eq!(
            parse_absolute_http_uri("http://svc.test:8080/p?q=1"),
            Some(("svc.test".to_string(), 8080, "/p?q=1".to_string()))
        );
        assert_eq!(
            parse_absolute_http_uri("http://svc.test"),
            Some(("svc.test".to_string(), 80, "/".to_string()))
        );
        assert!(parse_absolute_http_uri("https://svc.test/x").is_none());
        assert_eq!(
            split_authority("[::1]:443", 80),
            Some(("::1".to_string(), 443))
        );
        assert_eq!(
            split_authority("127.0.0.1", 80),
            Some(("127.0.0.1".to_string(), 80))
        );
        assert_eq!(
            split_authority("svc.test:", 80),
            Some(("svc.test".to_string(), 80))
        );
        assert!(split_authority("svc.test:0", 80).is_none());
    }

    fn timeouts() -> ResponseTimeouts {
        ResponseTimeouts {
            head: Duration::from_secs(5),
            body_idle: Duration::from_secs(5),
        }
    }

    async fn forward_raw(raw: &[u8], budget: usize, preview: usize) -> (Vec<u8>, ForwardedBody) {
        let mut reader = TokioBufReader::new(Cursor::new(raw));
        let response = read_head(&mut reader).await.unwrap().unwrap();
        let mut output = Vec::new();
        let body = forward_response(
            &mut reader,
            &mut output,
            "GET",
            response.status().unwrap(),
            &response,
            ResponseLimits {
                max_buffered_body: budget,
                preview_limit: preview,
                timeouts: timeouts(),
            },
        )
        .await
        .unwrap();
        (output, body)
    }

    #[tokio::test]
    async fn small_response_stays_buffered_with_content_length() {
        let (output, body) = forward_raw(
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nX-Test: yes\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n",
            8,
            crate::capture::CAPTURE_BODY_LIMIT,
        )
        .await;
        assert_eq!(body.bytes, 5);
        assert_eq!(body.preview, b"abcde");
        assert!(!body.truncated);
        assert!(!body.connection_close);
        let text = String::from_utf8(output).unwrap();
        assert!(text.starts_with("HTTP/1.1 200 "), "{text}");
        assert!(text.contains("Content-Length: 5\r\n"));
        assert!(!text.contains("Transfer-Encoding"));
        assert!(text.ends_with("\r\n\r\nabcde"));
    }

    #[tokio::test]
    async fn large_known_length_streams_without_buffering_the_prefix() {
        let raw = b"HTTP/1.1 200 OK\r\nContent-Length: 12\r\n\r\nhello world!";
        let (output, body) = forward_raw(raw, 4, 3).await;
        assert_eq!(body.bytes, 12);
        assert_eq!(body.preview, b"hel");
        assert!(body.truncated);
        assert!(!body.connection_close);
        let text = String::from_utf8(output).unwrap();
        assert!(text.contains("Content-Length: 12\r\n"));
        assert!(text.ends_with("\r\n\r\nhello world!"));
    }

    #[tokio::test]
    async fn chunked_response_crossing_budget_streams_prefix_then_rest() {
        let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n4\r\ndefg\r\n0\r\nX-Trailer: dropped\r\n\r\n";
        let (output, body) = forward_raw(raw, 5, 4).await;
        assert_eq!(body.bytes, 7);
        assert_eq!(body.preview, b"abcd");
        assert!(body.truncated);
        assert!(body.connection_close);
        let text = String::from_utf8(output).unwrap();
        assert!(text.contains("Connection: close\r\n"));
        assert!(!text.contains("Content-Length"));
        assert!(text.ends_with("\r\n\r\nabcdefg"));
    }

    #[tokio::test]
    async fn close_delimited_response_streams_and_counts_real_bytes() {
        let (output, body) = forward_raw(
            b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\n\r\n0123456789",
            3,
            4,
        )
        .await;
        assert_eq!(body.bytes, 10);
        assert_eq!(body.preview, b"0123");
        assert!(body.truncated);
        assert!(body.connection_close);
        let text = String::from_utf8(output).unwrap();
        assert!(text.contains("Connection: close\r\n"));
        assert!(text.ends_with("\r\n\r\n0123456789"));
    }

    #[tokio::test]
    async fn response_reaches_client_before_upstream_finishes() {
        // 上游发出头与前缀后停住：客户端必须先收到它们，才能放行剩余正文。
        // 回归的是「又整体缓冲成大 Vec」而不是只验证最终字节相等。
        use tokio::io::duplex;
        use tokio::sync::oneshot;
        let (upstream, mut origin) = duplex(64);
        let (client, mut proxy) = duplex(64);
        let (release, wait) = oneshot::channel();
        let writer = tokio::spawn(async move {
            origin
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 12\r\n\r\nhello ")
                .await
                .unwrap();
            let _ = wait.await;
            origin.write_all(b"world!").await.unwrap();
        });
        let forwarding = tokio::spawn(async move {
            let mut reader = TokioBufReader::new(upstream);
            let response = read_head(&mut reader).await.unwrap().unwrap();
            forward_response(
                &mut reader,
                &mut proxy,
                "GET",
                200,
                &response,
                ResponseLimits {
                    max_buffered_body: 4,
                    preview_limit: 64,
                    timeouts: timeouts(),
                },
            )
            .await
            .unwrap()
        });
        let mut client = TokioBufReader::new(client);
        let head = read_head(&mut client).await.unwrap().unwrap();
        assert_eq!(head.header("content-length"), Some("12"));
        let mut prefix = [0u8; 6];
        tokio::time::timeout(Duration::from_secs(1), client.read_exact(&mut prefix))
            .await
            .expect("prefix must arrive while upstream is still open")
            .unwrap();
        assert_eq!(&prefix, b"hello ");
        release.send(()).unwrap();
        let mut rest = [0u8; 6];
        client.read_exact(&mut rest).await.unwrap();
        assert_eq!(&rest, b"world!");
        let body = forwarding.await.unwrap();
        assert_eq!(body.bytes, 12);
        writer.await.unwrap();
    }

    struct Stalled;
    impl tokio::io::AsyncRead for Stalled {
        fn poll_read(
            self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
            _buf: &mut tokio::io::ReadBuf<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            std::task::Poll::Pending
        }
    }

    #[tokio::test]
    async fn stalled_response_head_and_body_have_idle_deadlines() {
        let mut head_reader = TokioBufReader::new(Stalled);
        let error = tokio::time::timeout(
            Duration::from_secs(1),
            read_response_head(
                &mut head_reader,
                ResponseTimeouts {
                    head: Duration::from_millis(5),
                    body_idle: Duration::from_millis(5),
                }
                .head,
            ),
        )
        .await
        .expect("idle timeout must fire without an outer test timeout")
        .unwrap_err();
        assert!(matches!(error, HttpError::ReadTimedOut(_)));

        let raw = b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\n";
        let mut reader = TokioBufReader::new(Cursor::new(&raw[..]).chain(Stalled));
        let response = read_head(&mut reader).await.unwrap().unwrap();
        let mut output = Vec::new();
        let error = tokio::time::timeout(
            Duration::from_secs(1),
            forward_response(
                &mut reader,
                &mut output,
                "GET",
                200,
                &response,
                ResponseLimits {
                    max_buffered_body: 1,
                    preview_limit: 64,
                    timeouts: ResponseTimeouts {
                        head: Duration::from_secs(1),
                        body_idle: Duration::from_millis(5),
                    },
                },
            ),
        )
        .await
        .expect("body idle timeout must fire")
        .unwrap_err();
        assert!(matches!(error, HttpError::ReadTimedOut(_)));
    }

    #[tokio::test]
    async fn truncated_content_length_is_an_error_not_a_short_success() {
        let raw = b"HTTP/1.1 200 OK\r\nContent-Length: 8\r\n\r\nabc";
        let mut reader = TokioBufReader::new(Cursor::new(raw));
        let response = read_head(&mut reader).await.unwrap().unwrap();
        let mut output = Vec::new();
        let error = forward_response(
            &mut reader,
            &mut output,
            "GET",
            200,
            &response,
            ResponseLimits {
                max_buffered_body: 16,
                preview_limit: 64,
                timeouts: timeouts(),
            },
        )
        .await
        .unwrap_err();
        assert!(matches!(error, HttpError::BadBody(_)), "{error:?}");
    }

    #[test]
    fn forwarding_filters_hop_scoped_headers() {
        let request = msg(
            "GET http://a.test/ HTTP/1.1",
            &[
                ("connection", "keep-alive"),
                ("proxy-authorization", "Basic aaa"),
                ("host", "a.test"),
            ],
        );
        let forwarded = forward_request_headers(&request);
        assert!(
            forwarded
                .iter()
                .all(|(name, _)| name != "proxy-authorization" && name != "connection")
        );
        let upgrade = msg(
            "GET / HTTP/1.1",
            &[
                ("connection", "Upgrade, HTTP2-Settings"),
                ("upgrade", "websocket"),
            ],
        );
        assert!(upgrade.is_upgrade_request());
        assert!(
            forward_request_headers(&upgrade)
                .iter()
                .any(|(name, _)| name == "connection")
        );
    }
}
