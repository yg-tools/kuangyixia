//! 框一下 · Tauri 应用库。
//!
//! `core` 平台无关；`platform/desktop.rs` 用 xcap/enigo/arboard 一份代码通吃三平台。
//! 所有 IPC 命令接的是真实实现，无占位。

pub mod commands;
pub mod core;
pub mod hotkey;
pub mod platform;
pub mod settings;
pub mod settings_cmd;
pub mod scroll_control;
pub mod state;

use std::sync::atomic::Ordering;
use std::sync::Mutex;
use tauri::{
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    Manager,
};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // 必须早于 WebView2 环境创建；只设置本程序及其子进程，不改用户环境。
    #[cfg(target_os = "windows")]
    std::env::set_var("WEBVIEW2_DEFAULT_BACKGROUND_COLOR", "00000000");
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(w) = app.get_webview_window("main") { let _ = w.set_focus(); }
        }))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_autostart::Builder::new().build())
        .manage(state::AppState::default())
        .setup(|app| {
            let handle = app.handle().clone();
            hotkey::configure_overlay(&handle);
            // 按用户配置注册热键（每个键独立，失败不影响其他的）
            // ensure_file：首次启动就把默认配置落盘
            let cfg = settings::Settings::ensure_file();
            let report = hotkey::register_all(&handle, &cfg.hotkeys);
            let failed_hotkeys = report.failed.clone();
            if !failed_hotkeys.is_empty() {
                eprintln!("部分热键注册失败（可能被其他程序占用）：{:?}", failed_hotkeys);
            }
            // 把注册报告存起来，前端可在设置页查看
            app.manage(std::sync::Mutex::new(report));

            // 启动只常驻托盘；说明与设置由用户主动打开。
            // 不改写原有 onboarding_done 配置。

            // 托盘：右键菜单（退出/截图/长截图），左键唤起框选。
            // 关键：TrayIcon 必须交给 App 托管，不能只绑局部变量——否则 setup 返回即 Drop，
            // 托盘消失；配合 skipTaskbar 就会出现「既无托盘也无任务栏图标」→ 用户无法退出。
            let quit = MenuItem::with_id(app, "quit", "退出 KYX", true, None::<&str>)?;
            let capture = MenuItem::with_id(app, "capture", "框选截图", true, None::<&str>)?;
            let scroll = MenuItem::with_id(app, "scroll", "滚动长截图", true, None::<&str>)?;
            let pin_unpassthrough = MenuItem::with_id(app, "pin_unpassthrough", "取消贴图穿透", false, None::<&str>)?;
            let pin_close_all = MenuItem::with_id(app, "pin_close_all", "关闭全部贴图", false, None::<&str>)?;
            let guide = MenuItem::with_id(app, "guide", "使用说明 / 设置", true, None::<&str>)?;
            let sep1 = PredefinedMenuItem::separator(app)?;
            let sep2 = PredefinedMenuItem::separator(app)?;
            let menu = Menu::with_items(
                app,
                &[&capture, &scroll, &sep1, &pin_unpassthrough, &pin_close_all, &sep2, &guide, &quit],
            )?;
            app.manage(commands::TrayPinMenu {
                unpassthrough: pin_unpassthrough,
                close_all: pin_close_all,
            });
            let icon = tauri::image::Image::from_bytes(tray_icon_bytes())?;
            let tray = TrayIconBuilder::with_id("main-tray")
                .icon(icon)
                .tooltip("KYX — 右键退出")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click { button: MouseButton::Left,
                                                 button_state: MouseButtonState::Up, .. } = event {
                        let app = tray.app_handle();
                        hotkey::capture_key(app, "capture", "Tray");
                    }
                })
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "quit" => {
                        #[cfg(windows)]
                        crate::platform::win_share::cleanup_own_clip();
                        app.exit(0);
                    }
                    "capture" => hotkey::capture_key(app, "capture", "Tray"),
                    "scroll" => hotkey::capture_key(app, "capture_scroll", "Tray"),
                    "pin_unpassthrough" => commands::restore_pin_passthrough(app),
                    "pin_close_all" => commands::close_all_pins(app),
                    "guide" => hotkey::capture_key(app, "guide", "Tray"),
                    id if id.starts_with("pinm:") => commands::handle_pin_menu_event(app, id),
                    _ => {}
                })
                .build(app)?;
            // 交给 App 托管，存活到进程结束
            app.manage(Mutex::new(Some(tray)));
            if !failed_hotkeys.is_empty() {
                let tip = format!("热键未全部生效：{}", failed_hotkeys.join("；"));
                commands::set_tray_tooltip(app.handle(), &tip);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::cmd_capture,
            commands::cmd_snapshot_preview,
            commands::cmd_snapshot_crop,
            commands::cmd_capture_timing,
            commands::cmd_snapshot_ready,
            commands::cmd_hover_window,
            commands::cmd_capture_scroll_start,
            commands::cmd_capture_scroll_push,
            commands::cmd_capture_scroll_finish,
            commands::cmd_capture_scroll_run,
            commands::cmd_capture_scroll_stop,
            commands::cmd_capture_scroll_status,
            commands::cmd_capture_scroll_preview,
            commands::cmd_capture_scroll_control,
            commands::cmd_capture_end,
            commands::cmd_overlay_visible,
            commands::cmd_stitch_frames,
            commands::cmd_pick_color,
            commands::cmd_output,
            commands::cmd_ocr,
            commands::cmd_ocr_get,
            commands::cmd_ocr_copy,
            commands::cmd_save_image,
            commands::cmd_pin,
            commands::cmd_pin_get,
            commands::cmd_pin_set_opacity,
            commands::cmd_pin_menu,
            commands::cmd_pin_ocr,
            commands::cmd_pin_copy,
            commands::cmd_pin_save,
            commands::cmd_pin_close_all,
            commands::cmd_quit,
            commands::cmd_tray_notice,
            settings_cmd::cmd_settings_get,
            settings_cmd::cmd_settings_annotation_preferences,
            settings_cmd::cmd_settings_save_hotkeys,
            settings_cmd::cmd_settings_set_autostart,
            settings_cmd::cmd_settings_onboarding,
            settings_cmd::cmd_settings_set_save_dir,
            settings_cmd::cmd_settings_pick_save_dir,
            settings_cmd::cmd_settings_open_save_dir,
        ])
        .on_window_event(|window, event| match event {
            tauri::WindowEvent::CloseRequested { api, .. } => {
                if window.label() == "scroll-preview" {
                    api.prevent_close();
                    let _ = window.hide();
                    if let Ok(mut s) = window.state::<state::AppState>().scroll_status.lock() { s.preview_visible = false; }
                    return;
                }
                if window.label() == "scroll-control" {
                    window.state::<state::AppState>().stop.store(true, Ordering::SeqCst);
                } else if commands::is_pin_label(window.label()) || window.label() == "ocr" {
                    // 贴图和识别结果关掉只关自己，不退出程序
                }
            }
            tauri::WindowEvent::Destroyed => {
                if commands::is_pin_label(window.label()) {
                    commands::remove_pin_state(window.app_handle(), window.label());
                }
            }
            _ => {}
        })
        .build(tauri::generate_context!())
        .expect("启动 KYX 失败")
        .run(|_app, event| {
            if let tauri::RunEvent::Exit = event {
                #[cfg(windows)]
                crate::platform::win_share::cleanup_own_clip();
            }
        });
}

fn pick_tray_size(sm_cxsmicon: i32) -> u32 {
    match sm_cxsmicon {
        ..=16 => 16,
        17..=20 => 20,
        21..=24 => 24,
        25..=28 => 28,
        _ => 32,
    }
}

fn tray_icon_bytes() -> &'static [u8] {
    #[cfg(target_os = "windows")]
    let target = {
        #[link(name = "user32")]
        extern "system" { fn GetSystemMetrics(index: i32) -> i32; }
        pick_tray_size(unsafe { GetSystemMetrics(49) })
    };
    #[cfg(not(target_os = "windows"))]
    let target = 32u32;

    match target {
        16 => include_bytes!("../icons/tray-16.png"),
        20 => include_bytes!("../icons/tray-20.png"),
        24 => include_bytes!("../icons/tray-24.png"),
        28 => include_bytes!("../icons/tray-28.png"),
        _ => include_bytes!("../icons/tray-32.png"),
    }
}

#[allow(dead_code)]
fn _stop_all(state: &state::AppState) { state.stop.store(true, Ordering::SeqCst); }

#[cfg(test)]
mod tests {
    use super::pick_tray_size;

    #[test]
    fn picks_exact_tray_size_across_standard_windows_dpi_scales() {
        assert_eq!(pick_tray_size(16), 16); // 100%
        assert_eq!(pick_tray_size(20), 20); // 125%
        assert_eq!(pick_tray_size(24), 24); // 150%
        assert_eq!(pick_tray_size(28), 28); // 175%
        assert_eq!(pick_tray_size(32), 32); // 200%
        assert_eq!(pick_tray_size(40), 32); // 250%+
    }
}
