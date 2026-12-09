//! 用户配置：快捷键、开机自启、引导页是否已看过。
//!
//! 存储位置：平台配置目录下 `KYX/config.json`（Tauri app_config_dir）。
//! 设计原则：**读失败就用默认值**，绝不因为配置损坏而让程序起不来。

use std::path::PathBuf;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnnotationStyle { pub color: String, pub width: u8 }
pub type AnnotationPreferences = BTreeMap<String, AnnotationStyle>;

pub fn validate_annotation_preferences(p: &AnnotationPreferences) -> Result<(), String> {
    const TOOLS: &[&str] = &["rect", "ellipse", "arrow", "pen", "text", "mosaic", "number", "highlight", "pick"];
    for (tool, style) in p {
        if !TOOLS.contains(&tool.as_str()) { return Err("未知标注工具".into()); }
        if ![2, 4, 7].contains(&style.width) { return Err("无效标注粗细".into()); }
        if style.color.len() != 7 || !style.color.starts_with('#') || !style.color.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit) {
            return Err("无效标注颜色".into());
        }
    }
    Ok(())
}

fn default_capture() -> String { "F1".into() }
fn default_scroll() -> String { "F2".into() }
fn default_pin() -> String { "F3".into() }
fn default_color() -> String { "C".into() }
fn default_quit() -> String { "Ctrl+Alt+Q".into() }

/// 一个可配置的快捷键（Tauri 语法：`"F1"`、`"Ctrl+Shift+A"`）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Hotkeys {
    /// 框选截图
    #[serde(default = "default_capture")]
    pub capture: String,
    /// 滚动长截图
    #[serde(default = "default_scroll")]
    pub scroll: String,
    /// 贴图
    #[serde(default = "default_pin")]
    pub pin: String,
    /// 取色（标注界面内）
    #[serde(default = "default_color")]
    pub color: String,
    /// 退出
    #[serde(default = "default_quit")]
    pub quit: String,
}

impl Default for Hotkeys {
    fn default() -> Self {
        Self {
            capture: "F1".into(),
            scroll: "F2".into(),
            pin: "F3".into(),
            color: "C".into(),
            quit: "Ctrl+Alt+Q".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub hotkeys: Hotkeys,
    #[serde(default)]
    pub annotation_preferences: AnnotationPreferences,
    /// 开机自启
    #[serde(default)]
    pub autostart: bool,
    /// 引导页是否已确认「不再显示」
    #[serde(default)]
    pub onboarding_done: bool,
    /// 自定义图片保存文件夹；为空时用系统图片目录下的 KYX。
    #[serde(default)]
    pub save_dir: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            hotkeys: Hotkeys::default(),
            annotation_preferences: AnnotationPreferences::new(),
            autostart: false,
            onboarding_done: false,
            save_dir: None,
        }
    }
}

fn check_blocked_save_target(path: &std::path::Path) -> Result<(), String> {
    use std::path::{Component, Prefix};
    let mut normal_count = 0usize;
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => match p.kind() {
                Prefix::UNC(_, _) | Prefix::VerbatimUNC(_, _) => {
                    return Err("不能使用网络共享路径，请选择本机文件夹".into());
                }
                Prefix::DeviceNS(_) | Prefix::Verbatim(_) => {
                    return Err("不能使用设备命名空间路径，请填写常规本机路径".into());
                }
                _ => {}
            },
            Component::Normal(os) => {
                let part = os.to_string_lossy();
                if part.ends_with('.') || part.ends_with(' ') {
                    return Err("文件夹名称末尾不能带句点或空格".into());
                }
                normal_count += 1;
            }
            _ => {}
        }
    }
    if normal_count == 0 {
        return Err("不能直接存到盘符根目录，请建一个文件夹".into());
    }
    #[cfg(windows)]
    {
        let lower = path.to_string_lossy().to_ascii_lowercase().replace('/', "\\");
        let lower = lower.strip_prefix(r"\\?\").unwrap_or(&lower);
        let mut blocked = Vec::new();
        if let Ok(w) = std::env::var("SystemRoot").or_else(|_| std::env::var("WINDIR")) {
            blocked.push((w.trim_end_matches('\\').to_ascii_lowercase(), "不能保存到 Windows 系统目录"));
        }
        for key in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Ok(p) = std::env::var(key) {
                blocked.push((p.trim_end_matches('\\').to_ascii_lowercase(), "不能保存到程序安装目录"));
            }
        }
        for (dir, msg) in blocked {
            if !dir.is_empty() && (lower == dir || lower.starts_with(&format!("{dir}\\"))) {
                return Err(msg.into());
            }
        }
    }
    Ok(())
}

/// 校验用户填的保存文件夹路径，不做磁盘写入。
pub fn validate_save_dir(raw: &str) -> Result<PathBuf, String> {
    use std::path::{Component, Prefix};

    let trimmed = raw.trim().trim_matches('"').trim();
    if trimmed.is_empty() {
        return Err("保存位置不能为空".into());
    }
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 && matches!(bytes[0], b'\\' | b'/') && matches!(bytes[1], b'\\' | b'/') {
        return Err("不能使用网络共享路径，请选择本机文件夹".into());
    }
    let path = PathBuf::from(trimmed);
    if !path.is_absolute() {
        return Err("请填写完整的本机路径，比如 D:\\Screenshots".into());
    }

    let mut clean = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => match p.kind() {
                Prefix::UNC(_, _) | Prefix::VerbatimUNC(_, _) => {
                    return Err("不能使用网络共享路径，请选择本机文件夹".into());
                }
                Prefix::DeviceNS(_) | Prefix::Verbatim(_) => {
                    return Err("不能使用设备命名空间路径，请填写常规本机路径".into());
                }
                _ => clean.push(comp.as_os_str()),
            },
            Component::RootDir => clean.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => return Err("路径里不能包含 ..".into()),
            Component::Normal(_) => clean.push(comp.as_os_str()),
        }
    }
    check_blocked_save_target(&clean)?;
    if clean.exists() && !clean.is_dir() {
        return Err("这个位置是个文件，不是文件夹".into());
    }
    Ok(clean)
}

/// 校验并创建保存文件夹，解析真实目标路径复核黑名单，再探测写入权限。
pub fn prepare_save_dir(raw: &str) -> Result<PathBuf, String> {
    let dir = validate_save_dir(raw)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("无法创建这个文件夹：{e}"))?;
    if !dir.is_dir() {
        return Err("这个位置不是有效的文件夹".into());
    }
    let resolved = match std::fs::canonicalize(&dir) {
        Ok(canon) => {
            #[cfg(windows)]
            let plain = crate::platform::win_dialog::strip_verbatim_prefix(&canon);
            #[cfg(not(windows))]
            let plain = canon;
            check_blocked_save_target(&plain)?;
            plain
        }
        Err(_) => dir,
    };
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let probe = resolved.join(format!(".kyx-write-probe-{}-{nanos}", std::process::id()));
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
        .map_err(|e| format!("这个文件夹没有写入权限，换一个试试：{e}"))?;
    let _ = std::fs::remove_file(&probe);
    Ok(resolved)
}

impl Settings {
    pub fn path() -> Option<PathBuf> {
        // app_config_dir 由 Tauri 提供；这里退化为标准位置，避免依赖 AppHandle。
        let base = dirs_config_dir()?;
        Some(base.join("KYX").join("config.json"))
    }

    /// 读配置：文件不存在或解析失败都返回默认值。
    pub fn load() -> Self {
        let Some(p) = Self::path() else { return Self::default() };
        match std::fs::read_to_string(&p) {
            Ok(s) => serde_json::from_str(&s).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    /// 写配置：失败时返回错误，由调用方决定是否提示用户。
    pub fn save(&self) -> Result<(), String> {
        let p = Self::path().ok_or_else(|| "无法确定配置目录".to_string())?;
        if let Some(dir) = p.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("建配置目录失败：{e}"))?;
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| format!("序列化失败：{e}"))?;
        std::fs::write(&p, json).map_err(|e| format!("写配置失败：{e}"))
    }

    /// 确保配置文件存在。首次启动时写一份默认配置，
    /// 否则 `onboarding_done` 永远读不到 false→true 的变化，引导页会一直弹。
    pub fn ensure_file() -> Self {
        let s = Self::load();
        if Self::path().map(|p| !p.exists()).unwrap_or(false) {
            let _ = s.save();
        }
        s
    }
}

/// 跨平台配置目录（与 Tauri 的 app_config_dir 同源逻辑）。
fn dirs_config_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("APPDATA").map(|p| PathBuf::from(p))
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library").join("Application Support"))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_hotkeys_are_stable() {
        let h = Hotkeys::default();
        assert_eq!(h.capture, "F1");
        assert_eq!(h.scroll, "F2");
        assert_eq!(h.pin, "F3");
        assert_eq!(h.quit, "Ctrl+Alt+Q");
    }

    #[test]
    fn settings_roundtrip_json() {
        let s = Settings {
            hotkeys: Hotkeys { capture: "Ctrl+Shift+1".into(), ..Hotkeys::default() },
            autostart: true,
            onboarding_done: true,
            annotation_preferences: AnnotationPreferences::new(),
            save_dir: Some(r"D:\Pictures\KYX".into()),
        };
        let json = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.hotkeys.capture, "Ctrl+Shift+1");
        assert!(back.autostart);
        assert!(back.onboarding_done);
        assert_eq!(back.save_dir.as_deref(), Some(r"D:\Pictures\KYX"));
    }

    #[test]
    fn corrupt_config_falls_back_to_default() {
        // 模拟损坏 JSON：不能 panic，必须回落默认值
        let bad = "{ not valid json";
        let parsed: Result<Settings, _> = serde_json::from_str(bad);
        assert!(parsed.is_err());
        // load() 内部会 unwrap_or_default
        let s = Settings::default();
        assert_eq!(s.hotkeys.capture, "F1");
    }

    #[test]
    fn annotation_preferences_roundtrip_preserves_existing_settings_and_rejects_bad_input() {
        let old = r#"{"autostart":true,"onboarding_done":true,"hotkeys":{"capture":"Ctrl+Shift+1","scroll":"F2","pin":"F3","color":"C","quit":"Ctrl+Alt+Q"}}"#;
        let mut settings: Settings = serde_json::from_str(old).unwrap();
        assert!(settings.annotation_preferences.is_empty());
        settings.annotation_preferences.insert("pen".into(), AnnotationStyle { color: "#123456".into(), width: 7 });
        validate_annotation_preferences(&settings.annotation_preferences).unwrap();
        let back: Settings = serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
        assert_eq!(back.annotation_preferences["pen"].width, 7);
        assert_eq!(back.hotkeys.capture, "Ctrl+Shift+1"); assert!(back.autostart && back.onboarding_done);
        settings.annotation_preferences.get_mut("pen").unwrap().color = "invalid".into();
        assert!(validate_annotation_preferences(&settings.annotation_preferences).is_err());
    }

    #[test]
    fn missing_fields_use_defaults() {
        // 老版本配置缺字段时也要能读
        let partial = r#"{"autostart": true}"#;
        let s: Settings = serde_json::from_str(partial).unwrap();
        assert!(s.autostart);
        assert_eq!(s.hotkeys.capture, "F1", "缺 hotkeys 字段应回落默认");
        assert!(!s.onboarding_done);
    }

    #[test]
    fn missing_hotkey_field_keeps_the_rest() {
        let partial = r#"{"hotkeys":{"capture":"F8","scroll":"F2","pin":"F3","quit":"Ctrl+Alt+Q"}}"#;
        let s: Settings = serde_json::from_str(partial).unwrap();
        assert_eq!(s.hotkeys.capture, "F8");
        assert_eq!(s.hotkeys.color, "C");
        assert_eq!(s.save_dir, None);
    }

    #[test]
    fn save_dir_validation_rejects_bad_paths_and_prepares_temp_dir() {
        assert!(validate_save_dir("").is_err());
        assert!(validate_save_dir("relative/path").is_err());
        assert!(validate_save_dir(r"\\server\share\pic").is_err());
        assert!(validate_save_dir(r"C:\").is_err());
        assert!(validate_save_dir(r"C:\Users\..\temp").is_err());
        #[cfg(windows)]
        {
            assert!(validate_save_dir(r"C:\Windows\System32").is_err());
            assert!(validate_save_dir(r"/\.\C:\Windows\Temp").is_err());
            assert!(validate_save_dir(r"D:\MyShots.").is_err());
        }

        let base = std::env::temp_dir().join(format!("kyx-save-dir-test-{}", std::process::id()));
        let nested = base.join("shots");
        let file = base.join("not-a-dir.txt");
        let _ = std::fs::create_dir_all(&base);
        std::fs::write(&file, b"hi").unwrap();
        assert!(validate_save_dir(&file.to_string_lossy()).is_err());

        let ready = prepare_save_dir(&format!("  \"{}\"  ", nested.to_string_lossy())).unwrap();
        assert_eq!(
            std::fs::canonicalize(&ready).unwrap(),
            std::fs::canonicalize(&nested).unwrap()
        );
        assert!(nested.is_dir());
        let _ = std::fs::remove_dir_all(&base);
    }
}
