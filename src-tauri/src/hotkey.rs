//! 全局热键：从用户配置读取，支持运行时重新注册（改快捷键即时生效）。
//!
//! 每个热键**独立注册、独立报错**：不能因为 F1 被别的截图软件占用，
//! 就让后面的热键（尤其退出的 Ctrl+Alt+Q）一起失效——那等于把用户锁死。

use std::sync::atomic::Ordering;

use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

use crate::settings::Hotkeys;

#[derive(Debug, Clone, serde::Serialize)]
pub struct HotkeyEvent {
    pub action: &'static str,
    pub key: String,
    pub snapshot_id: Option<u64>,
}

/// 注册结果：哪些成功、哪些失败（失败通常是键被别的程序占用）。
#[derive(Debug, Clone, serde::Serialize, Default)]
pub struct RegisterReport {
    pub ok: Vec<String>,
    pub failed: Vec<String>,
}

/// 仅关闭本程序捕获窗口的 DWM 显隐动画，不修改系统动画设置。
pub fn configure_overlay(app: &AppHandle) {
    #[cfg(target_os = "windows")]
    if let Some(win) = app.get_webview_window("main") {
        #[link(name = "dwmapi")]
        extern "system" {
            fn DwmSetWindowAttribute(hwnd: *mut std::ffi::c_void, attribute: u32,
                value: *const std::ffi::c_void, size: u32) -> i32;
        }
        if let Ok(hwnd) = win.hwnd() {
            let disabled: i32 = 1;
            let result = unsafe { DwmSetWindowAttribute(hwnd.0 as _, 3,
                &disabled as *const _ as _, std::mem::size_of_val(&disabled) as u32) };
            if result < 0 { eprintln!("关闭截图窗口动画失败：{result:#x}"); }
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = app;
}

/// 把主窗口铺到光标所在显示器并显示。仅截图期间置顶。
fn prepare_overlay(app: &AppHandle) -> Option<crate::platform::Rect> {
    if let Err(e) = enable_cancel(app) { eprintln!("取消快捷键不可用：{e}"); }
    let Some(win) = app.get_webview_window("main") else { return None };

    if let Some(state) = app.try_state::<crate::state::AppState>() {
        if let Ok(mut origin) = state.parked_origin.lock() { *origin = None; }
    }

    let (x, y, w, h) = match (app.cursor_position(), app.primary_monitor()) {
        (Ok(cur), Ok(Some(mon))) => {
            let chosen = app.available_monitors().ok()
                .and_then(|list| list.into_iter().find(|m| {
                    let p = m.position();
                    let s = m.size();
                    cur.x >= p.x as f64 && cur.x < (p.x + s.width as i32) as f64
                        && cur.y >= p.y as f64 && cur.y < (p.y + s.height as i32) as f64
                }))
                .unwrap_or(mon);
            let p = chosen.position();
            let s = chosen.size();
            (p.x, p.y, s.width, s.height)
        }
        (_, Ok(Some(mon))) => {
            let p = mon.position();
            let s = mon.size();
            (p.x, p.y, s.width, s.height)
        }
        _ => (0, 0, 1920, 1080),
    };

    if win.outer_position().ok() != Some(PhysicalPosition::new(x, y)) {
        let _ = win.set_position(PhysicalPosition::new(x, y));
    }
    if win.inner_size().ok() != Some(PhysicalSize::new(w, h)) {
        let _ = win.set_size(PhysicalSize::new(w, h));
    }
    let _ = win.set_always_on_top(true);
    Some(crate::platform::Rect::new(x, y, w, h))
}

fn reveal_overlay(app: &AppHandle) {
    prepare_overlay(app);
    if let Err(e) = set_overlay_visible(app, true) { eprintln!("显示截图窗口失败：{e}"); }
}

/// 设置只使用居中的有界窗口，不沿用截图捕获层的整屏尺寸。
fn reveal_guide(app: &AppHandle) {
    let Some(win) = app.get_webview_window("main") else { return };
    let _ = app.global_shortcut().unregister("Esc");
    if let Some(state) = app.try_state::<crate::state::AppState>() {
        if let Ok(mut origin) = state.parked_origin.lock() { *origin = None; }
    }
    let monitor = app.cursor_position().ok()
        .and_then(|cur| app.monitor_from_point(cur.x, cur.y).ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten())
        .or_else(|| win.current_monitor().ok().flatten());
    if let Some(m) = monitor {
        let scale = m.scale_factor().max(1.0);
        let area = m.work_area();
        let lw = (area.size.width as f64 / scale - 40.0).clamp(320.0, 760.0);
        let lh = (area.size.height as f64 / scale - 40.0).clamp(300.0, 680.0);
        let pw = (lw * scale).round().max(320.0) as u32;
        let ph = (lh * scale).round().max(300.0) as u32;
        let px = area.position.x + ((area.size.width as i32 - pw as i32) / 2).max(0);
        let py = area.position.y + ((area.size.height as i32 - ph as i32) / 2).max(0);
        // 先移入目标显示器完成 DPI 切换，再设物理尺寸，避免异构多屏缩放比错乱
        let _ = win.set_position(PhysicalPosition::new(px, py));
        let _ = win.set_size(PhysicalSize::new(pw, ph));
        if win.outer_position().ok() != Some(PhysicalPosition::new(px, py)) {
            let _ = win.set_position(PhysicalPosition::new(px, py));
        }
    } else {
        let _ = win.set_size(tauri::LogicalSize::new(760.0, 680.0));
        let _ = win.center();
    }
    let _ = win.set_always_on_top(false);
    let _ = win.show();
    let _ = win.set_focus();
}

/// Windows 下先移出可见桌面再隐藏，避免透明 WebView 收起时的整屏白帧。
/// 原点只保存一次，Esc 和前端重复收尾不会用停放坐标覆盖它。
pub fn set_overlay_visible(app: &AppHandle, visible: bool) -> Result<(), String> {
    let win = app.get_webview_window("main").ok_or("截图窗口不存在")?;
    let state = app.state::<crate::state::AppState>();
    if visible {
        // Focused WebView handles Escape locally, including IME and inline text.
        let _ = app.global_shortcut().unregister("Esc");
        let origin = state.parked_origin.lock().map_err(|_| "窗口位置锁中毒")?.take();
        if let Some((x, y, width, height)) = origin {
            win.set_position(PhysicalPosition::new(x, y)).map_err(|e| e.to_string())?;
            if win.inner_size().ok() != Some(PhysicalSize::new(width, height)) {
                win.set_size(PhysicalSize::new(width, height)).map_err(|e| e.to_string())?;
            }
        }
        win.set_always_on_top(true).map_err(|e| e.to_string())?;
        if !win.is_visible().unwrap_or(false) { win.show().map_err(|e| e.to_string())?; }
        win.set_focus().map_err(|e| e.to_string())?;
    } else {
        #[cfg(target_os = "windows")]
        {
            let need_park = state.parked_origin.lock().map_err(|_| "窗口位置锁中毒")?.is_none();
            if need_park {
                let pos = win.outer_position().map_err(|e| e.to_string())?;
                let size = win.inner_size().map_err(|e| e.to_string())?;
                let mut origin = state.parked_origin.lock().map_err(|_| "窗口位置锁中毒")?;
                if origin.is_none() {
                    *origin = Some((pos.x, pos.y, size.width, size.height));
                }
                drop(origin);
                win.set_position(PhysicalPosition::new(-32000, -32000)).map_err(|e| e.to_string())?;
            }
        }
        win.hide().map_err(|e| e.to_string())?;
        win.set_always_on_top(false).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn hide_overlay(app: &AppHandle) {
    let _ = app.global_shortcut().unregister("Esc");
    if let Err(e) = set_overlay_visible(app, false) { eprintln!("收起截图窗口失败：{e}"); }
}

pub fn reveal_for_tray(app: &AppHandle) { reveal_overlay(app); }

fn emit(app: &AppHandle, action: &'static str, key: &str) {
    let _ = app.emit("kxy://hotkey", HotkeyEvent { action, key: key.to_string(), snapshot_id: None });
}

pub fn capture_key(app: &AppHandle, action: &'static str, key: &str) {
    if let Some(state) = app.try_state::<crate::state::AppState>() {
        if state.is_scroll_running() {
            if action == "capture_scroll" {
                state.stop.store(true, Ordering::SeqCst);
            }
            return;
        }
        state.bump_ocr_epoch();
        state.stop.store(true, Ordering::SeqCst);
    }
    if action == "capture" {
        use crate::platform::Capture;
        let started = std::time::Instant::now();
        let result = (|| -> Result<u64, String> {
            if let Some(win) = app.get_webview_window("main") {
                if win.is_visible().unwrap_or(false) { set_overlay_visible(app, false)?; }
            }
            let rect = prepare_overlay(app).ok_or("截图窗口不存在")?;
            let desktop = crate::platform::desktop::Desktop::new().map_err(|e| e.to_string())?;
            let frame = desktop.grab(rect).map_err(|e| e.to_string())?;
            let state = app.state::<crate::state::AppState>();
            let id = state.snapshot_sequence.fetch_add(1, Ordering::SeqCst) + 1;
            *state.snapshot.lock().map_err(|_| "定格帧锁中毒")? = Some(crate::core::snapshot::Snapshot { id, origin: (rect.x, rect.y), frame });
            Ok(id)
        })();
        match result {
            Ok(id) => {
                eprintln!("F1 定格采集 {}ms", started.elapsed().as_millis());
                let _ = app.emit("kxy://hotkey", HotkeyEvent { action, key: key.into(), snapshot_id: Some(id) });
            }
            Err(e) => {
                eprintln!("F1 定格失败：{e}");
                crate::commands::set_tray_tooltip(app, &format!("截图失败：{e}"));
                let _ = app.emit("kxy://hotkey", HotkeyEvent { action: "capture_error", key: e, snapshot_id: None });
                hide_overlay(app);
            }
        }
        return;
    }
    if let Some(state) = app.try_state::<crate::state::AppState>() {
        if let Ok(mut frozen) = state.snapshot.lock() { *frozen = None; }
    }
    if action == "guide" { reveal_guide(app); } else { reveal_overlay(app); }
    emit(app, action, key);
}

fn register_global(
    app: &AppHandle,
    spec: &str,
    label: &str,
    on_press: impl Fn(&AppHandle) + Send + Sync + 'static,
    report: &mut RegisterReport,
) {
    if !allowed_as_global(spec) {
        report.failed.push(format!("{label} {spec}：裸字母不能做全局热键"));
        return;
    }
    match register_one(app, spec, on_press) {
        Ok(()) => report.ok.push(format!("{label} {spec}")),
        Err(e) => report.failed.push(format!("{label} {spec}：{}", describe_register_error(&e))),
    }
}

/// 解析并注册一个快捷键。返回 Ok 表示注册成功。
fn register_one(
    app: &AppHandle,
    spec: &str,
    on_press: impl Fn(&AppHandle) + Send + Sync + 'static,
) -> Result<(), String> {
    let sc: Shortcut = spec.parse().map_err(|e| format!("快捷键格式无效 '{spec}'：{e}"))?;
    app.global_shortcut()
        .on_shortcut(sc, move |app, _s, e| {
            if e.state() == ShortcutState::Pressed {
                on_press(app);
            }
        })
        .map_err(|e| e.to_string())
}

fn describe_register_error(e: &str) -> String {
    let lower = e.to_ascii_lowercase();
    if lower.contains("already registered") {
        "已被其他程序占用".into()
    } else {
        format!("注册失败：{e}")
    }
}

/// 按配置注册全部热键。先注销旧的，避免重复注册冲突。
pub fn register_all(app: &AppHandle, hk: &Hotkeys) -> RegisterReport {
    let gs = app.global_shortcut();
    let cancel_active = gs.is_registered("Esc");
    let _ = gs.unregister_all();

    let mut report = RegisterReport::default();

    // ---------- 退出保险：最先注册 ----------
    register_global(app, &hk.quit, "退出", |app| {
        #[cfg(windows)]
        crate::platform::win_share::cleanup_own_clip();
        app.exit(0);
    }, &mut report);

    // ---------- 截图 ----------
    {
        let spec = hk.capture.clone();
        let s2 = spec.clone();
        register_global(app, &spec, "截图", move |app| capture_key(app, "capture", &s2), &mut report);
    }

    // ---------- 滚动长截图 ----------
    {
        let spec = hk.scroll.clone();
        let s2 = spec.clone();
        register_global(app, &spec, "长截图", move |app| capture_key(app, "capture_scroll", &s2), &mut report);
    }

    // ---------- 贴图 ----------
    {
        let spec = hk.pin.clone();
        let s2 = spec.clone();
        register_global(app, &spec, "贴图", move |app| emit(app, "pin", &s2), &mut report);
    }

    // 取色只在标注窗口本地匹配，任何裸字母都不要 RegisterHotKey。

    // 设置页改键时保持当前会话的取消入口；常驻托盘不占用 Esc。
    if cancel_active {
        if let Err(e) = enable_cancel(app) { report.failed.push(format!("取消 Esc：{e}")); }
    }
    report
}

pub fn enable_cancel(app: &AppHandle) -> Result<(), String> {
    if app.global_shortcut().is_registered("Esc") { return Ok(()); }
    register_one(app, "Esc", |app| {
        for (label, w) in app.webview_windows() {
            if label == "ocr" || crate::commands::is_pin_label(&label) {
                if w.is_focused().unwrap_or(false) { let _ = w.close(); return; }
            }
        }
        if let Some(state) = app.try_state::<crate::state::AppState>() {
            state.bump_ocr_epoch();
            if state.is_scroll_running() {
                if let Ok(mut s) = state.scroll_status.lock() {
                    if !s.stopping {
                        s.cancelled = true;
                        s.stopping = true;
                    }
                }
            }
            state.stop.store(true, Ordering::SeqCst);
        }
        // Focused editor owns Escape (text/menu/capture). Hidden scrolling still exits here.
        let focused = app.get_webview_window("main").is_some_and(|w| w.is_focused().unwrap_or(false));
        if !focused { hide_overlay(app); }
        emit(app, "cancel", "Esc");
    })
}

/// 统一用库解析后的 ID 判重，Ctrl/Control、大小写别名也不能绕过。
pub fn validate_hotkeys(hk: &Hotkeys) -> Result<(), String> {
    let mut used = std::collections::HashMap::new();
    let esc: Shortcut = "Esc".parse().map_err(|e| format!("{e}"))?;
    used.insert(esc.id(), "取消");
    for (label, spec) in [
        ("退出", &hk.quit), ("截图", &hk.capture), ("长截图", &hk.scroll),
        ("贴图", &hk.pin), ("取色", &hk.color),
    ] {
        let sc: Shortcut = spec.parse().map_err(|e| format!("{label}快捷键无效：{e}"))?;
        if let Some(previous) = used.insert(sc.id(), label) {
            return Err(format!("{label}与{previous}快捷键重复：{spec}"));
        }
        if *label != *"取色" && !allowed_as_global(spec) {
            return Err(format!("{label}快捷键「{spec}」缺少修饰键；字母键不能全局注册"));
        }
    }
    Ok(())
}

fn is_function_key(spec: &str) -> bool {
    let u = spec.trim().to_ascii_uppercase();
    let Some(rest) = u.strip_prefix('F') else { return false };
    rest.parse::<u32>().ok().is_some_and(|n| (1..=24).contains(&n))
}

fn allowed_as_global(spec: &str) -> bool {
    spec.contains('+') || is_function_key(spec)
}

#[cfg(test)]
fn is_local_color(spec: &str) -> bool {
    let key: Result<Shortcut, _> = spec.parse();
    let local: Shortcut = "C".parse().expect("固定快捷键有效");
    key.map(|k| k.id() == local.id()).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_duplicate_aliases_reserved_escape_and_bad_syntax() {
        let mut keys = Hotkeys::default();
        assert!(validate_hotkeys(&keys).is_ok());
        keys.capture = "Control+Alt+Q".into();
        assert!(validate_hotkeys(&keys).is_err());
        keys.capture = "Escape".into();
        assert!(validate_hotkeys(&keys).is_err());
        keys.capture = "".into();
        assert!(validate_hotkeys(&keys).is_err());
        assert!(is_local_color("KeyC"));
        assert!(!is_local_color("Ctrl+C"));
        keys.capture = "B".into();
        assert!(validate_hotkeys(&keys).is_err());
        keys.capture = "F1".into();
        keys.color = "B".into();
        assert!(validate_hotkeys(&keys).is_ok());
    }
    #[test]
    fn already_registered_hotkey_is_plain_chinese() {
        let msg = describe_register_error(
            "HotKey already registered: HotKey { mods: Modifiers(0x0), key: F2, id: 161 }",
        );
        assert_eq!(msg, "已被其他程序占用");
        assert!(!msg.contains("Modifiers"));
    }
}
