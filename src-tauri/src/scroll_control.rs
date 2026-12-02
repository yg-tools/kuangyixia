//! 长截图期间的独立操作条。主捕获层收起后，用户仍可切换模式、完成或取消。
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindowBuilder};

use crate::platform::Rect;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScrollMode { #[default] Manual, Auto }

#[derive(Debug, Clone, Default, Serialize)]
pub struct ScrollStatus {
    pub request_id: u64,
    pub mode: ScrollMode,
    pub frames: usize,
    pub height: usize,
    pub hint: String,
    pub stopping: bool,
    pub can_undo: bool,
    pub preview_revision: u64,
    pub preview_visible: bool,
    #[serde(skip)]
    pub undo_requested: bool,
    /// 点了「保存」而不是「复制」。不发给操作条。
    #[serde(skip)]
    pub save_requested: bool,
    /// 点了「标注」：收尾最后一屏后送入标注画布，不直接写剪贴板。
    #[serde(skip)]
    pub annotate_requested: bool,
    /// 点了「识别」。循环里拿走当前长图去识别，不结束这次截图。
    #[serde(skip)]
    pub ocr_requested: bool,
    /// 识别还在进行。操作条用来显示「正在识别」并挡住连点。
    pub ocr_running: bool,
    /// 识别结束提示保留一小段时间，避免被下一帧正常滚动立刻冲掉。
    #[serde(skip)]
    pub ocr_hint_until: Option<std::time::Instant>,
    pub cancelled: bool,
}

pub fn show(app: &AppHandle, roi: Rect) -> Result<(), String> {
    let (cx, cy) = roi.center();
    let monitor = app.available_monitors().map_err(|e| e.to_string())?.into_iter().find(|m| {
        let p = m.position(); let s = m.size();
        cx >= p.x && cy >= p.y && cx < p.x + s.width as i32 && cy < p.y + s.height as i32
    }).or_else(|| app.primary_monitor().ok().flatten()).ok_or("找不到操作条所在显示器")?;
    let s = monitor.scale_factor();
    let p = monitor.position(); let size = monitor.size();
    // 与 F1 相同：选框右对齐、相距 8 CSS 像素；下方放不下才翻到上方。
    let gap = (8.0 * s).round().max(1.0) as i32;
    // 手动、自动、识别、标注、保存、复制排在一行；窄屏时 CSS 自动收起次要按钮文字。
    let width = ((588.0 * s).round() as i32).min((size.width as i32 - gap * 2).max(1));
    let height = (42.0 * s).round().max(1.0) as i32;
    let left = p.x + gap;
    let top = p.y + gap;
    let right = p.x + size.width as i32 - gap;
    let bottom = p.y + size.height as i32 - gap;
    let x = (roi.x + roi.w as i32 - width).clamp(left, (right - width).max(left));
    let below = roi.y + roi.h as i32 + gap;
    let above = roi.y - gap - height;
    let y = if below + height <= bottom { below }
        else if above >= top { above } else { (bottom - height).max(top) };
    let window = WebviewWindowBuilder::new(app, "scroll-control", WebviewUrl::App("scroll.html".into()))
        .title("KYX · 长截图")
        .inner_size(width as f64 / s, height as f64 / s).visible(false)
        .decorations(false).resizable(false).shadow(false)
        .always_on_top(true).skip_taskbar(true).focused(false)
        // Windows 使用 WDA_EXCLUDEFROMCAPTURE，避免操作条混入长图。
        .content_protected(true)
        .build().map_err(|e| e.to_string())?;
    window.set_position(PhysicalPosition::new(x, y)).map_err(|e| e.to_string())?;
    window.set_size(PhysicalSize::new(width as u32, height as u32)).map_err(|e| e.to_string())?;
    window.show().map_err(|e| e.to_string())?;
    let pw = ((320.0 * s).round() as i32).min((size.width as i32 - gap * 2).max(1));
    let ph = ((540.0 * s).round() as i32).min((size.height as i32 - gap * 2).max(1));
    let px = if roi.x + roi.w as i32 + gap + pw <= right { roi.x + roi.w as i32 + gap }
        else if roi.x - gap - pw >= left { roi.x - gap - pw }
        else { left };
    let py = roi.y.clamp(top, (bottom - ph).max(top));
    let preview_result = (|| -> Result<(), String> {
        let preview = WebviewWindowBuilder::new(app, "scroll-preview", WebviewUrl::App("scroll-preview.html".into()))
            .title("KYX · 已截预览").inner_size(pw as f64 / s, ph as f64 / s).visible(false)
            .decorations(false).resizable(false).shadow(false).always_on_top(true)
            .skip_taskbar(true).focused(false).content_protected(true)
            .build().map_err(|e| e.to_string())?;
        preview.set_position(PhysicalPosition::new(px, py)).map_err(|e| e.to_string())?;
        preview.set_size(PhysicalSize::new(pw as u32, ph as u32)).map_err(|e| e.to_string())?;
        preview.show().map_err(|e| e.to_string())?;
        Ok(())
    })();
    if preview_result.is_err() { close(app); }
    preview_result?;
    // 主选区层在开滚时已经收起。这里补一条和 F1 一样的内侧细边，标出正在截的范围。
    // 抓屏走桌面 BitBlt，边框必须排除在捕获之外，否则蓝线会进长图。
    if let Err(error) = open_selection_frame(app, roi, s) {
        close(app);
        return Err(error);
    }
    Ok(())
}

fn open_selection_frame(app: &AppHandle, roi: Rect, scale: f64) -> Result<(), String> {
    let window = WebviewWindowBuilder::new(app, "scroll-frame", WebviewUrl::App("scroll-frame.html".into()))
        .title("KYX · 选区")
        .inner_size((roi.w as f64 / scale).max(1.0), (roi.h as f64 / scale).max(1.0))
        .visible(false)
        .transparent(true)
        .no_redirection_bitmap(true)
        .decorations(false)
        .resizable(false)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focused(false)
        .focusable(false)
        .content_protected(true)
        .build()
        .map_err(|e| e.to_string())?;
    window.set_position(PhysicalPosition::new(roi.x, roi.y)).map_err(|e| e.to_string())?;
    window.set_size(PhysicalSize::new(roi.w, roi.h)).map_err(|e| e.to_string())?;
    // 边框盖在选区上，但不能收下滚轮和点击，否则页面滚不动。
    window.set_ignore_cursor_events(true).map_err(|e| e.to_string())?;
    window.show().map_err(|e| e.to_string())?;
    Ok(())
}

pub fn hide(app: &AppHandle) {
    for label in ["scroll-control", "scroll-preview", "scroll-frame"] {
        if let Some(window) = app.get_webview_window(label) { let _ = window.hide(); }
    }
}

pub fn close(app: &AppHandle) {
    for label in ["scroll-control", "scroll-preview", "scroll-frame"] {
        if let Some(window) = app.get_webview_window(label) { let _ = window.destroy(); }
    }
}
