//! 错误码与字段路径的中文名 —— **界面文案的唯一翻译点**。
//!
//! 服务端原文（`message`）本身已用中文写（见 `envboard-engine::api::error` 模块
//! 文档「界面呈现」一节）；这里只做两件界面自己的事：
//!
//! 1. 错误码（`invalid_config` 之类的契约字面量）翻成一句人话；
//! 2. 字段路径（`environment.listen.port`）翻成用户在表单上看到的字段名。
//!
//! 两边都**不认识的**就原样退回：契约要求错误可行动，宁可露出标识符也不能吞掉。

/// 错误码的中文名（界面用；契约字面量本身不改）。
pub fn code_label(code: envboard_engine::ErrorCode) -> &'static str {
    use envboard_engine::ErrorCode as C;
    match code {
        C::InvalidConfig => "配置不合法",
        C::NotFound => "找不到",
        C::Conflict => "状态冲突",
        C::PortConflict => "端口冲突",
        C::PortRangeExhausted => "端口区间耗尽",
        C::ConfigMismatch => "配置未生效",
        C::StoreFailure => "状态存储失败",
        C::InternalError => "内部错误",
    }
}

/// 字段路径的中文名。未知路径返回 `None`（由调用方决定退回原文）。
///
/// 列表项路径（`environment.insecure_hosts.3`）按前缀匹配到列表名，序号另附。
pub fn field_label(field: &str) -> Option<String> {
    // 列表项：`<list>.<index>`
    if let Some((head, index)) = field.rsplit_once('.')
        && let Ok(index) = index.parse::<usize>()
        && let Some(list) = list_label(head)
    {
        return Some(format!("{list} 第 {} 项", index + 1));
    }
    if let Some(list) = list_label(field) {
        return Some(list.to_owned());
    }
    let label = match field {
        "environment" => "环境定义",
        "environment.name" => "环境名称",
        "environment.listen" => "监听设置",
        "environment.listen.host" => "监听地址",
        "environment.listen.port" => "端口",
        "environment.rules" => "规则集",
        "environment.upstream" => "上游代理",
        "environment.description" => "描述",
        "environment.capture" => "记录抓包",
        "environment.proxy_user" => "代理用户名",
        "environment.proxy_password" => "代理密码",
        "environment.proxy_auth" => "旧的代理鉴权字段",
        "environment.options" => "已移除的 options 透传",
        "proxy" => "上游代理定义",
        "proxy.name" => "代理名称",
        "proxy.host" => "主机",
        "proxy.port" => "端口",
        "proxy.user" => "用户名",
        "proxy.password" => "密码",
        "rules" => "规则集",
        "rules.name" => "规则集名称",
        "rules.entries" => "规则正文",
        _ => return None,
    };
    Some(label.to_owned())
}

fn list_label(field: &str) -> Option<&'static str> {
    match field {
        "environment.insecure_hosts" => Some("放宽上游校验的域名"),
        "environment.mitm_hosts" => Some("HTTPS 解密白名单"),
        _ => None,
    }
}

/// 状态条 / 错误条的一行：`中文码 · 原文（中文字段）`。
///
/// 原文已经是中文；字段路径翻不出中文名时原样附上（可行动优先于好看）。
pub fn error_line(error: &envboard_engine::Error) -> String {
    let head = format!("{} · {}", code_label(error.code), error.message);
    match &error.field {
        Some(field) => {
            let named = field_label(field).unwrap_or_else(|| field.clone());
            format!("{head}（{named}）")
        }
        None => head,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_error_code_has_a_chinese_label() {
        use envboard_engine::ErrorCode as C;
        for code in [
            C::InvalidConfig,
            C::NotFound,
            C::Conflict,
            C::PortConflict,
            C::PortRangeExhausted,
            C::ConfigMismatch,
            C::StoreFailure,
            C::InternalError,
        ] {
            let label = code_label(code);
            assert!(
                label
                    .chars()
                    .any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
                "{code:?} 的中文名缺中文：{label}"
            );
        }
    }

    #[test]
    fn field_paths_map_to_the_labels_the_form_shows() {
        assert_eq!(field_label("environment.name").as_deref(), Some("环境名称"));
        assert_eq!(
            field_label("environment.listen.port").as_deref(),
            Some("端口")
        );
        assert_eq!(
            field_label("environment.insecure_hosts.2").as_deref(),
            Some("放宽上游校验的域名 第 3 项")
        );
        assert_eq!(
            field_label("environment.mitm_hosts").as_deref(),
            Some("HTTPS 解密白名单")
        );
        // 未知路径不猜。
        assert_eq!(field_label("environment.mystery"), None);
    }

    #[test]
    fn error_line_keeps_the_actionable_detail() {
        let error = envboard_engine::Error::at(
            envboard_engine::ErrorCode::InvalidConfig,
            "environment.listen.port",
            "端口 16600 已被占用",
        );
        assert_eq!(
            error_line(&error),
            "配置不合法 · 端口 16600 已被占用（端口）"
        );
    }
}
