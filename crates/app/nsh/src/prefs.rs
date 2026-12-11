//! 界面偏好（`<state_dir>/ui.json`）：主题三档落盘在**状态目录**，不跟窗口走。
//!
//! 文件形状与旧 Tauri 形态**逐键一致**（`{"theme":"light|dark|system"}`，
//! `flatten` 保住其它字段）：同一份状态目录里升级换代，用户的主题偏好原样保留，
//! 不因为是新壳就重置。
//!
//! 路径规则不在这里拼：`Prepared::ui_prefs_file` 由组合根交付（只有一份真值）。
//!
//! 读一律宽容：坏文件、未知值都回落 `None`，永不拦启动；写是原子替换
//! （临时文件 + rename），半路崩掉不会留下半个 JSON。

use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

/// 所有偏好写共用一个进程内写门：读—改—写必须是同一个临界区。
static WRITE_LOCK: Mutex<()> = Mutex::new(());
static NEXT_TMP: AtomicU64 = AtomicU64::new(0);

/// 主题三档（`ui.json` 的 `theme` 值，与桌面形态的 `ThemeChoice` 同值）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeChoice {
    Light,
    Dark,
    System,
}

impl ThemeChoice {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            "system" => Some(Self::System),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::System => "system",
        }
    }

    /// 界面上那三档的名字（按钮与标题栏都用它，别处不再各写一份）。
    pub fn label(self) -> &'static str {
        match self {
            Self::Light => "浅色",
            Self::Dark => "深色",
            Self::System => "跟随系统",
        }
    }

    /// 落到 NSH 的外观开关（`set_color_scheme`）。
    pub fn appearance(self) -> nsh_core::platform::Appearance {
        match self {
            Self::Light => nsh_core::platform::Appearance::Light,
            Self::Dark => nsh_core::platform::Appearance::Dark,
            Self::System => nsh_core::platform::Appearance::System,
        }
    }
}

/// 读一条偏好（只认 `theme`）。文件不在 / 坏 / 值不认识 → `None`。
pub fn theme(path: &Path) -> Option<ThemeChoice> {
    let raw = std::fs::read_to_string(path).ok()?;
    let value: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let theme = value.get("theme")?.as_str()?;
    ThemeChoice::parse(theme)
}

/// 读 `close_to_tray`（关窗后常驻托盘）。缺省是 `true`：envboard 的核心价值是
/// 代理一直挂着，关窗即退会把抓包会话一起关掉。文件不在 / 坏 / 值不是布尔 →
/// 回落 `None`，由调用方决定默认。
pub fn close_to_tray(path: &Path) -> Option<bool> {
    let raw = std::fs::read_to_string(path).ok()?;
    let value: serde_json::Value = serde_json::from_str(&raw).ok()?;
    value.get("close_to_tray")?.as_bool()
}

/// 写 `close_to_tray`，同样保住其余键。
pub fn set_close_to_tray(path: &Path, on: bool) -> std::io::Result<()> {
    write_key(path, "close_to_tray", serde_json::Value::Bool(on))
}

/// 读 `sidebar_collapsed`（侧栏收起为图标轨）。缺省展开（`false`）：
/// 新用户先看到完整导航，收起是主动选择，写盘后跨会话记住。
pub fn sidebar_collapsed(path: &Path) -> Option<bool> {
    let raw = std::fs::read_to_string(path).ok()?;
    let value: serde_json::Value = serde_json::from_str(&raw).ok()?;
    value.get("sidebar_collapsed")?.as_bool()
}

/// 写 `sidebar_collapsed`，同样保住其余键。
pub fn set_sidebar_collapsed(path: &Path, collapsed: bool) -> std::io::Result<()> {
    write_key(
        path,
        "sidebar_collapsed",
        serde_json::Value::Bool(collapsed),
    )
}

fn write_key(path: &Path, key: &str, value: serde_json::Value) -> std::io::Result<()> {
    let _write = WRITE_LOCK.lock().unwrap();
    let mut object = std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
        .and_then(|value| match value {
            serde_json::Value::Object(map) => Some(map),
            _ => None,
        })
        .unwrap_or_default();
    object.insert(key.to_owned(), value);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let raw = serde_json::to_vec_pretty(&serde_json::Value::Object(object))
        .map_err(std::io::Error::other)?;
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("ui.json");
    let tmp = path.with_file_name(format!(
        "{file_name}.{}.{}.tmp",
        std::process::id(),
        NEXT_TMP.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&tmp, raw)?;
    if let Err(error) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(error);
    }
    Ok(())
}

/// 写 `theme` 并保住文件里其余的键（`window` 等由桌面形态写，不许被这里抹掉）。
pub fn set_theme(path: &Path, choice: ThemeChoice) -> std::io::Result<()> {
    write_key(
        path,
        "theme",
        serde_json::Value::String(choice.as_str().to_owned()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("eb-m4-prefs-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn missing_or_broken_file_reads_none() {
        let dir = temp_dir("missing");
        assert_eq!(theme(&dir.join("ui.json")), None);
        std::fs::write(dir.join("ui.json"), "{ not json").unwrap();
        assert_eq!(theme(&dir.join("ui.json")), None);
        std::fs::write(dir.join("ui.json"), r#"{"theme":"sepia"}"#).unwrap();
        assert_eq!(theme(&dir.join("ui.json")), None);
    }

    #[test]
    fn writing_keeps_the_other_keys() {
        let dir = temp_dir("keep");
        let path = dir.join("ui.json");
        std::fs::write(
            &path,
            r#"{"theme":"light","window":{"x":10.0,"y":20.0,"width":800.0,"height":600.0,"maximized":false,"physical":true}}"#,
        )
        .unwrap();
        set_theme(&path, ThemeChoice::Dark).unwrap();
        let raw = std::fs::read_to_string(&path).unwrap();
        assert_eq!(theme(&path), Some(ThemeChoice::Dark));
        assert!(raw.contains("\"window\""), "写入时把别的键丢了：{raw}");
        assert!(!dir.join("ui.json.tmp").exists(), "临时文件没清掉");
    }

    #[test]
    fn concurrent_writes_keep_both_keys_and_leave_no_temp_files() {
        let dir = temp_dir("concurrent");
        let path = dir.join("ui.json");
        std::fs::write(&path, r#"{"window":{"width":800.0}}"#).unwrap();
        let mut handles = Vec::new();
        for index in 0..32 {
            let path = path.clone();
            handles.push(std::thread::spawn(move || {
                if index % 2 == 0 {
                    set_theme(&path, ThemeChoice::Dark).unwrap();
                } else {
                    set_close_to_tray(&path, false).unwrap();
                }
            }));
        }
        for handle in handles {
            handle.join().unwrap();
        }
        assert_eq!(theme(&path), Some(ThemeChoice::Dark));
        assert_eq!(close_to_tray(&path), Some(false));
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(raw.contains("\"window\""), "并发写把 window 丢了：{raw}");
        assert!(
            std::fs::read_dir(&dir).unwrap().all(|entry| !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with(".tmp")),
            "并发写留下临时文件"
        );
    }

    #[test]
    fn close_to_tray_reads_bool_and_defaults_to_none() {
        let dir = temp_dir("tray");
        let path = dir.join("ui.json");
        assert_eq!(close_to_tray(&path), None, "文件不在时不该猜");
        std::fs::write(&path, r#"{"theme":"dark"}"#).unwrap();
        assert_eq!(close_to_tray(&path), None, "没这个键时不该猜");
        std::fs::write(&path, r#"{"close_to_tray":"no"}"#).unwrap();
        assert_eq!(close_to_tray(&path), None, "不是布尔就当没写");
        set_close_to_tray(&path, false).unwrap();
        assert_eq!(close_to_tray(&path), Some(false));
        // 两个键各自写、互不覆盖。
        set_theme(&path, ThemeChoice::Light).unwrap();
        set_close_to_tray(&path, true).unwrap();
        assert_eq!(theme(&path), Some(ThemeChoice::Light));
        assert_eq!(close_to_tray(&path), Some(true));
    }

    #[test]
    fn sidebar_collapsed_round_trips_and_preserves_other_keys() {
        let dir = temp_dir("sidebar");
        let path = dir.join("ui.json");
        assert_eq!(sidebar_collapsed(&path), None, "文件不在时不该猜");
        set_sidebar_collapsed(&path, true).unwrap();
        assert_eq!(sidebar_collapsed(&path), Some(true));
        // 写侧栏键不抹掉主题与托盘键。
        set_theme(&path, ThemeChoice::Dark).unwrap();
        set_sidebar_collapsed(&path, false).unwrap();
        assert_eq!(theme(&path), Some(ThemeChoice::Dark));
        assert_eq!(sidebar_collapsed(&path), Some(false));
    }
}
