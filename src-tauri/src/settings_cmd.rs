//! 设置相关 IPC：读写配置、应用快捷键、开关开机自启。

use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};
use tauri_plugin_autostart::ManagerExt as AutostartExt;

use crate::commands::CmdResult;
use crate::hotkey::{self, RegisterReport};
use crate::settings::{
    prepare_save_dir, validate_save_dir, AnnotationPreferences, Hotkeys, Settings,
    validate_annotation_preferences,
};

/// 前端拿到的完整设置快照
#[derive(Debug, Clone, Serialize)]
pub struct SettingsView {
    pub hotkeys: Hotkeys,
    pub annotation_preferences: AnnotationPreferences,
    pub autostart: bool,
    pub onboarding_done: bool,
    /// 系统实际的自启状态（可能与配置不一致，以系统为准）
    pub autostart_actual: bool,
    /// 启动或上次保存时没注册上的全局热键
    pub hotkey_failed: Vec<String>,
    /// 当前实际生效的图片保存目录
    pub save_dir: String,
    /// 默认的图片保存目录
    pub save_dir_default: String,
    /// 是否正在使用自定义保存目录
    pub save_dir_custom: bool,
    /// 上次自定义路径不可用时的提示
    #[serde(skip_serializing_if = "Option::is_none")]
    pub save_dir_warning: Option<String>,
}

pub fn default_save_dir(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .picture_dir()
        .or_else(|_| app.path().document_dir())
        .map(|d| d.join("KYX"))
        .map_err(|e| format!("无法取得图片目录：{e}"))
}

/// 解析保存图片时的实际目录。若用户设置了自定义目录，必须可用，不静默存到别处。
pub fn resolve_save_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let s = Settings::load();
    if let Some(raw) = s.save_dir.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        return prepare_save_dir(raw).map_err(|e| format!("自定义保存位置「{raw}」不可用：{e}"));
    }
    let def = default_save_dir(app)?;
    std::fs::create_dir_all(&def).map_err(|e| format!("无法创建默认保存目录：{e}"))?;
    Ok(def)
}

fn hotkey_failed(app: &AppHandle) -> Vec<String> {
    app.try_state::<Mutex<RegisterReport>>()
        .and_then(|s| s.lock().ok().map(|r| r.failed.clone()))
        .unwrap_or_default()
}

fn store_report(app: &AppHandle, report: RegisterReport) {
    let failed = report.failed.clone();
    if let Some(state) = app.try_state::<Mutex<RegisterReport>>() {
        if let Ok(mut g) = state.lock() {
            *g = report;
        }
    }
    let tip = if failed.is_empty() {
        String::new()
    } else {
        format!("热键未全部生效：{}", failed.join("；"))
    };
    crate::commands::set_tray_tooltip(app, &tip);
}

fn evaluate_save_dir(configured: Option<&str>, default_dir: &str) -> (String, bool, Option<String>) {
    let Some(raw) = configured.map(str::trim).filter(|p| !p.is_empty()) else {
        return (default_dir.to_string(), false, None);
    };
    match validate_save_dir(raw) {
        Ok(p) if p.is_dir() => (p.to_string_lossy().into_owned(), true, None),
        Ok(p) => (
            p.to_string_lossy().into_owned(),
            true,
            Some(format!(
                "找不到保存文件夹「{}」；保存截图会报错，请插回磁盘、重新选择或点「恢复默认」",
                p.display()
            )),
        ),
        Err(e) => (
            raw.to_string(),
            true,
            Some(format!("自定义保存位置不可用（{e}），请重新选择或点「恢复默认」")),
        ),
    }
}

fn snapshot(app: &AppHandle) -> SettingsView {
    let s = Settings::load();
    let actual = app.autolaunch().is_enabled().unwrap_or(false);
    let default_dir = default_save_dir(app)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (save_dir, save_dir_custom, save_dir_warning) =
        evaluate_save_dir(s.save_dir.as_deref(), &default_dir);
    SettingsView {
        hotkeys: s.hotkeys,
        annotation_preferences: s.annotation_preferences,
        autostart: s.autostart,
        onboarding_done: s.onboarding_done,
        autostart_actual: actual,
        hotkey_failed: hotkey_failed(app),
        save_dir,
        save_dir_default: default_dir,
        save_dir_custom,
        save_dir_warning,
    }
}

#[tauri::command]
pub fn cmd_settings_get(app: AppHandle) -> Result<CmdResult<SettingsView>, String> {
    Ok(CmdResult::ok(snapshot(&app)))
}

#[derive(Debug, Deserialize)]
pub struct SaveHotkeysArgs {
    pub capture: String,
    pub scroll: String,
    pub pin: String,
    pub color: String,
    pub quit: String,
}

#[derive(Debug, Serialize)]
pub struct SaveHotkeysResult {
    pub saved: bool,
    pub ok: Vec<String>,
    pub failed: Vec<String>,
}

/// 保存并立即应用新快捷键。失败的键会回滚到旧配置，避免用户改坏了没法用。
#[tauri::command]
pub fn cmd_settings_save_hotkeys(
    app: AppHandle, args: SaveHotkeysArgs,
) -> Result<CmdResult<SaveHotkeysResult>, String> {
    let mut s = Settings::load();
    let old = s.hotkeys.clone();

    let new = Hotkeys {
        capture: args.capture.trim().to_string(),
        scroll: args.scroll.trim().to_string(),
        pin: args.pin.trim().to_string(),
        color: args.color.trim().to_string(),
        quit: args.quit.trim().to_string(),
    };

    // 退出键必须有，否则用户可能无法退出
    if new.quit.is_empty() {
        return Ok(CmdResult::err("退出快捷键不能为空"));
    }

    hotkey::validate_hotkeys(&new)?;
    let report = hotkey::register_all(&app, &new);

    // 任意键失败都回滚，不能把失效快捷键写成已保存。
    if !report.failed.is_empty() {
        let failed_text = report.failed.join("；");
        let rollback = hotkey::register_all(&app, &old);
        store_report(&app, rollback.clone());
        let detail = if rollback.failed.is_empty() { "已恢复旧快捷键".to_string() }
            else { format!("恢复旧快捷键仍有失败：{}", rollback.failed.join("；")) };
        return Ok(CmdResult::err(format!("{failed_text}；{detail}")));
    }

    s.hotkeys = new;
    if let Err(e) = s.save() {
        let rollback = hotkey::register_all(&app, &old);
        store_report(&app, rollback.clone());
        return Ok(CmdResult::err(format!("保存失败：{e}；已尝试恢复旧快捷键，恢复失败项：{:?}", rollback.failed)));
    }

    store_report(&app, report.clone());
    Ok(CmdResult::ok(SaveHotkeysResult { saved: true, ok: report.ok, failed: report.failed }))
}

#[derive(Debug, Deserialize)]
pub struct SetAutostartArgs { pub enabled: bool }

#[derive(Debug, Serialize)]
pub struct SetAutostartResult { pub enabled: bool }

#[tauri::command]
pub fn cmd_settings_set_autostart(
    app: AppHandle, args: SetAutostartArgs,
) -> Result<CmdResult<SetAutostartResult>, String> {
    let la = app.autolaunch();
    let r = if args.enabled { la.enable() } else { la.disable() };
    if let Err(e) = r {
        return Ok(CmdResult::err(format!("设置开机自启失败：{e}")));
    }
    let actual = la.is_enabled().unwrap_or(false);

    let mut s = Settings::load();
    s.autostart = actual;
    let _ = s.save();

    Ok(CmdResult::ok(SetAutostartResult { enabled: actual }))
}

#[derive(Debug, Deserialize)]
pub struct OnboardingArgs { pub done: bool }

/// 标记引导页「不再显示」
#[tauri::command]
pub fn cmd_settings_onboarding(
    args: OnboardingArgs,
) -> Result<CmdResult<bool>, String> {
    let mut s = Settings::load();
    s.onboarding_done = args.done;
    if let Err(e) = s.save() {
        return Ok(CmdResult::err(format!("保存失败：{e}")));
    }
    Ok(CmdResult::ok(true))
}

#[tauri::command]
pub fn cmd_settings_annotation_preferences(args: AnnotationPreferences) -> Result<CmdResult<bool>, String> {
    validate_annotation_preferences(&args)?;
    let mut settings = Settings::load();
    settings.annotation_preferences = args;
    settings.save()?;
    Ok(CmdResult::ok(true))
}

#[derive(Debug, Deserialize)]
pub struct SetSaveDirArgs {
    pub dir: Option<String>,
}

#[tauri::command]
pub fn cmd_settings_set_save_dir(
    app: AppHandle, args: SetSaveDirArgs,
) -> Result<CmdResult<SettingsView>, String> {
    let next = match args.dir.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        None => None,
        Some(raw) => {
            let ready = prepare_save_dir(raw)?;
            Some(ready.to_string_lossy().into_owned())
        }
    };
    let mut s = Settings::load();
    s.save_dir = next;
    s.save()?;
    Ok(CmdResult::ok(snapshot(&app)))
}

#[tauri::command]
pub async fn cmd_settings_pick_save_dir(
    app: AppHandle,
) -> Result<CmdResult<Option<SettingsView>>, String> {
    let current = snapshot(&app);
    let candidate = PathBuf::from(&current.save_dir);
    let initial = if candidate.is_dir() {
        candidate
    } else {
        PathBuf::from(&current.save_dir_default)
    };
    #[cfg(windows)]
    let owner_hwnd = app
        .get_webview_window("main")
        .and_then(|w| w.hwnd().ok())
        .map(|h| h.0 as isize);
    let picked = tauri::async_runtime::spawn_blocking(move || {
        #[cfg(windows)]
        {
            crate::platform::win_dialog::pick_folder(Some(&initial), owner_hwnd)
        }
        #[cfg(not(windows))]
        {
            let _ = initial;
            Err("当前系统暂不支持在这里点选文件夹，请直接填写路径".to_string())
        }
    })
    .await
    .map_err(|e| format!("选择文件夹失败：{e}"))??;

    let Some(folder) = picked else {
        return Ok(CmdResult::ok(None));
    };
    let ready = prepare_save_dir(&folder.to_string_lossy())?;
    let mut s = Settings::load();
    s.save_dir = Some(ready.to_string_lossy().into_owned());
    s.save()?;
    Ok(CmdResult::ok(Some(snapshot(&app))))
}

#[tauri::command]
pub fn cmd_settings_open_save_dir(app: AppHandle) -> Result<CmdResult<bool>, String> {
    let s = Settings::load();
    let dir = if let Some(raw) = s.save_dir.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        let p = validate_save_dir(raw)?;
        if !p.is_dir() {
            return Err(format!("找不到保存文件夹「{}」，请插回磁盘、重新选择或恢复默认", p.display()));
        }
        p
    } else {
        let def = default_save_dir(&app)?;
        if !def.is_dir() {
            std::fs::create_dir_all(&def).map_err(|e| format!("无法创建默认保存目录：{e}"))?;
        }
        def
    };
    #[cfg(windows)]
    crate::platform::win_dialog::open_folder(&dir)?;
    #[cfg(target_os = "macos")]
    std::process::Command::new("open").arg(&dir).spawn().map_err(|e| format!("打开文件夹失败：{e}"))?;
    #[cfg(all(unix, not(target_os = "macos")))]
    std::process::Command::new("xdg-open").arg(&dir).spawn().map_err(|e| format!("打开文件夹失败：{e}"))?;
    Ok(CmdResult::ok(true))
}

#[cfg(test)]
mod tests {
    use super::evaluate_save_dir;

    #[test]
    fn missing_or_bad_custom_save_dir_keeps_reset_available_and_shows_configured_path() {
        let default_dir = r"C:\Users\Test\Pictures\KYX";
        let (dir, custom, warn) = evaluate_save_dir(None, default_dir);
        assert_eq!(dir, default_dir);
        assert!(!custom);
        assert!(warn.is_none());

        let missing = std::env::temp_dir()
            .join(format!("kyx-nonexistent-dir-{}", std::process::id()))
            .join("shots");
        let missing_str = missing.to_string_lossy().into_owned();
        let (dir, custom, warn) = evaluate_save_dir(Some(&missing_str), default_dir);
        assert_eq!(dir, missing_str);
        assert!(custom, "失效自定义目录仍须保持 custom=true 以显示恢复默认按钮");
        assert!(warn.is_some_and(|w| w.contains("恢复默认") && !w.contains("暂用默认目录")));

        let (dir, custom, warn) = evaluate_save_dir(Some(r"\\server\share\shots"), default_dir);
        assert_eq!(dir, r"\\server\share\shots");
        assert!(custom);
        assert!(warn.is_some());
    }
}
