//! 前端 ↔ Rust 的唯一 IPC 边界。
//!
//! 约定：所有命令返回 `CmdResult<T>`，前端按 `{ok, data, err}` 统一处理。
//! 平台能力由 `platform::desktop::Desktop`（xcap/enigo/arboard）提供，三平台同一份代码。
//! 长耗时工作（滚动循环）放在独立线程，用事件推进度，不阻塞 UI。

use std::sync::atomic::Ordering;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};

use crate::core::color::Rgb;
use crate::core::output::{OutputPlan, OutputTarget};
use crate::core::pin::{cascade_pin_origin, clamp_pin_opacity, make_pin_menu_id, parse_pin_menu_id, PinMenuAction};
use crate::core::scroll_pace::ScrollPace;
use crate::core::split::{split_vertical, SHARE_MAX_H};
use crate::core::stitch::{estimate_delta, stitch_frames, Frame, StitchConfig, Stitcher};
use crate::platform::desktop::Desktop;
use crate::platform::{css_rect_to_physical, Capture as _, Clipboard as _, Rect};
use crate::state::{AppState, PinEntry};

#[derive(Debug, Clone, Serialize)]
pub struct CmdResult<T: Serialize> {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub err: Option<String>,
}

impl<T: Serialize> CmdResult<T> {
    pub fn ok(data: T) -> Self { Self { ok: true, data: Some(data), err: None } }
    pub fn err(msg: impl Into<String>) -> Self { Self { ok: false, data: None, err: Some(msg.into()) } }
}

fn desktop() -> Result<Desktop, String> {
    Desktop::new().map_err(|e| e.to_string())
}

/// 完成长截图必须发布原尺寸图像，且读回核对后才报告已复制。
pub fn copy_scroll_frame(frame: &Frame) -> Result<(), String> {
    desktop()?.set_image(frame).map_err(|e| e.to_string())?;
    let mut clipboard = arboard::Clipboard::new().map_err(|e| format!("打开剪贴板核对失败：{e}"))?;
    let image = clipboard.get_image().map_err(|e| format!("读回剪贴板失败：{e}"))?;
    if image.width != frame.w || image.height != frame.h
        || image.bytes.len() != frame.w * frame.h * 4
        || !image.bytes.chunks_exact(4).zip(frame.rgb.chunks_exact(3)).all(|(a, b)| a[..3] == b[..]) {
        return Err("剪贴板读回图像与本次长图不一致".into());
    }
    Ok(())
}

// ---------------------------------------------------------------- 图像编解码

pub(crate) mod b64 {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    pub fn enc(data: &[u8]) -> String {
        let mut s = String::with_capacity((data.len() + 2) / 3 * 4);
        for c in data.chunks(3) {
            let n = ((c[0] as u32) << 16) | ((c.get(1).copied().unwrap_or(0) as u32) << 8)
                | c.get(2).copied().unwrap_or(0) as u32;
            s.push(T[((n >> 18) & 63) as usize] as char);
            s.push(T[((n >> 12) & 63) as usize] as char);
            s.push(if c.len() > 1 { T[((n >> 6) & 63) as usize] as char } else { '=' });
            s.push(if c.len() > 2 { T[(n & 63) as usize] as char } else { '=' });
        }
        s
    }
    pub fn dec(s: &str) -> Result<Vec<u8>, String> {
        fn v(c: u8) -> Result<u32, String> {
            match c {
                b'A'..=b'Z' => Ok((c - b'A') as u32),
                b'a'..=b'z' => Ok((c - b'a' + 26) as u32),
                b'0'..=b'9' => Ok((c - b'0' + 52) as u32),
                b'+' => Ok(62), b'/' => Ok(63), b'=' => Ok(0),
                _ => Err(format!("非法 base64 字符 {}", c as char)),
            }
        }
        let b = s.as_bytes();
        if b.len() % 4 != 0 { return Err("base64 长度不是 4 的倍数".into()); }
        let mut out = Vec::with_capacity(b.len() / 4 * 3);
        for c in b.chunks(4) {
            let n = (v(c[0])? << 18) | (v(c[1])? << 12) | (v(c[2])? << 6) | v(c[3])?;
            out.push((n >> 16) as u8);
            if c[2] != b'=' { out.push((n >> 8) as u8); }
            if c[3] != b'=' { out.push(n as u8); }
        }
        Ok(out)
    }
}

fn frame_to_dto(f: &Frame) -> ImageDto {
    ImageDto { w: f.w as u32, h: f.h as u32, rgb_base64: b64::enc(&f.rgb) }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageDto { pub w: u32, pub h: u32, pub rgb_base64: String }

fn dto_to_frame(d: &ImageDto) -> Result<Frame, String> {
    let rgb = b64::dec(&d.rgb_base64).map_err(|e| format!("图像解码失败：{e}"))?;
    Frame::from_rgb(d.w as usize, d.h as usize, rgb).map_err(|e| e.to_string())
}

fn encode_png_bytes(f: &Frame) -> Result<Vec<u8>, String> {
    use image::ImageEncoder;
    let mut buf = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new(&mut buf);
    encoder
        .write_image(
            &f.rgb,
            u32::try_from(f.w).map_err(|_| "图像宽度超出上限")?,
            u32::try_from(f.h).map_err(|_| "图像高度超出上限")?,
            image::ExtendedColorType::Rgb8,
        )
        .map_err(|e| format!("写 PNG 失败：{e}"))?;
    Ok(buf)
}


// ---------------------------------------------------------------- 静止截图

#[derive(Debug, Deserialize)]
pub struct CaptureArgs {
    pub x: i32, pub y: i32, pub w: u32, pub h: u32,
    /// `full` / `window` / `area`
    pub mode: Option<String>,
    pub snapshot_id: Option<u64>,
    /// 前端 `window.scaleFactor()`。缺省按 1.0（100% 缩放）处理。
    pub scale: Option<f64>,
    /// 窗口左上角在屏幕上的物理坐标（前端 `window.innerPosition()`）
    pub origin: Option<(i32, i32)>,
}

#[tauri::command]
pub fn cmd_capture(args: CaptureArgs, app: AppHandle, state: State<'_, AppState>) -> Result<CmdResult<ImageDto>, String> {
    if let Some(id) = args.snapshot_id {
        let frozen = state.snapshot.lock().map_err(|_| "定格帧锁中毒")?;
        let frozen = frozen.as_ref().filter(|s| s.id == id).ok_or("定格帧已失效，请重新截图")?;
        let bounds = Rect::new(frozen.origin.0, frozen.origin.1, frozen.frame.w as u32, frozen.frame.h as u32);
        let roi = css_rect_to_physical(Rect::new(args.x, args.y, args.w, args.h), args.scale.unwrap_or(1.0), args.origin.unwrap_or(frozen.origin), bounds);
        let frame = frozen.crop((roi.x - bounds.x) as usize, (roi.y - bounds.y) as usize, roi.w as usize, roi.h as usize)?;
        return Ok(CmdResult::ok(frame_to_dto(&frame)));
    }
    let d = desktop()?;
    let mode = args.mode.clone().unwrap_or_else(|| "area".into());
    let desktop_rect = d.desktop_bounds().map_err(|e| e.to_string())?;
    let scale = args.scale.unwrap_or(1.0);
    let origin = args.origin.unwrap_or((desktop_rect.x, desktop_rect.y));
    let to_phys = |r: Rect| css_rect_to_physical(r, scale, origin, desktop_rect);

    let roi = match mode.as_str() {
        "full" => desktop_rect,
        "window" => {
            let cursor = app.cursor_position().map_err(|e| e.to_string())?;
            d.window_rect_at(cursor.x.round() as i32, cursor.y.round() as i32).map_err(|e| e.to_string())?
                .unwrap_or_else(|| to_phys(Rect::new(args.x, args.y, args.w, args.h)))
        }
        _ => to_phys(Rect::new(args.x, args.y, args.w, args.h)),
    };
    let f = d.grab(roi).map_err(|e| e.to_string())?;
    Ok(CmdResult::ok(frame_to_dto(&f)))
}

/// Physical pixels relative to this frozen monitor; never query the live desktop.
#[derive(Debug, Deserialize)]
pub struct SnapshotCropArgs { pub snapshot_id: u64, pub x: usize, pub y: usize, pub w: usize, pub h: usize }
#[tauri::command]
pub async fn cmd_snapshot_crop(args: SnapshotCropArgs, state: State<'_, AppState>) -> Result<tauri::ipc::Response, String> {
    let frame = {
        let frozen = state.snapshot.lock().map_err(|_| "定格帧锁中毒")?;
        let snapshot = frozen.as_ref().filter(|s| s.id == args.snapshot_id).ok_or("定格帧已失效")?;
        snapshot.crop(args.x, args.y, args.w, args.h)?
    };
    let cropped = crate::core::snapshot::Snapshot { id: args.snapshot_id, origin: (0, 0), frame };
    Ok(tauri::ipc::Response::new(cropped.preview_bmp()?))
}

#[tauri::command]
pub fn cmd_capture_timing(stage: String, elapsed_ms: u64) -> Result<CmdResult<bool>, String> {
    if !["selection_ready", "output_hide"].contains(&stage.as_str()) { return Err("无效计时阶段".into()); }
    eprintln!("KYX {stage} {elapsed_ms}ms");
    Ok(CmdResult::ok(true))
}

#[tauri::command]
pub async fn cmd_snapshot_preview(id: u64, state: State<'_, AppState>) -> Result<tauri::ipc::Response, String> {
    let started = std::time::Instant::now();
    let frozen = state.snapshot.lock().map_err(|_| "定格帧锁中毒")?;
    let frozen = frozen.as_ref().filter(|s| s.id == id).ok_or("定格帧已失效")?;
    let bytes = frozen.preview_bmp()?;
    eprintln!("定格预览 {} 字节 / {}ms", bytes.len(), started.elapsed().as_millis());
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
pub fn cmd_snapshot_ready(id: u64, elapsed_ms: u64, state: State<'_, AppState>) -> Result<CmdResult<bool>, String> {
    let frozen = state.snapshot.lock().map_err(|_| "定格帧锁中毒")?;
    if frozen.as_ref().is_some_and(|s| s.id == id) {
        eprintln!("定格传输、解码与显示完成 {}ms", elapsed_ms);
    }
    Ok(CmdResult::ok(true))
}

#[derive(Debug, Deserialize)]
pub struct HoverWindowArgs { pub x: i32, pub y: i32 }

#[tauri::command]
pub async fn cmd_hover_window(args: HoverWindowArgs) -> Result<CmdResult<Option<Rect>>, String> {
    let rect = desktop()?.window_behind_overlay(args.x, args.y).map_err(|e| e.to_string())?;
    Ok(CmdResult::ok(rect))
}

// ---------------------------------------------------------------- 滚动捕获（前端推帧路径，联调用）

#[derive(Debug, Deserialize)]
pub struct ScrollStartArgs {
    pub x: i32, pub y: i32, pub w: u32, pub h: u32,
    pub max_height: Option<usize>, pub max_frames: Option<usize>,
}

#[tauri::command]
pub fn cmd_capture_scroll_start(
    state: State<'_, AppState>, args: ScrollStartArgs,
) -> Result<CmdResult<ScrollStartResult>, String> {
    let mut s = state.scroll.lock().map_err(|e| e.to_string())?;
    s.reset();
    s.active = true;
    s.roi = Some((args.x, args.y, args.w, args.h));
    if let Some(v) = args.max_height { s.config.max_height = v; }
    if let Some(v) = args.max_frames { s.config.max_frames = v; }
    Ok(CmdResult::ok(ScrollStartResult { session: true, roi: [args.w, args.h] }))
}

#[derive(Debug, Serialize)]
pub struct ScrollStartResult { pub session: bool, pub roi: [u32; 2] }

#[derive(Debug, Serialize)]
pub struct ScrollPushResult { pub frames: usize, pub last_delta: usize, pub residual: f64 }

#[tauri::command]
pub fn cmd_capture_scroll_push(
    state: State<'_, AppState>, args: ImageDto,
) -> Result<CmdResult<ScrollPushResult>, String> {
    let frame = dto_to_frame(&args)?;
    let mut s = state.scroll.lock().map_err(|e| e.to_string())?;
    if !s.active { return Ok(CmdResult::err("没有进行中的滚动会话")); }
    let (last_delta, residual) = if let Some(prev) = s.frames.last() {
        let (d, r, _) = estimate_delta(prev, &frame, &s.config).map_err(|e| e.to_string())?;
        (d, r)
    } else { (0, 0.0) };
    s.frames.push(frame);
    Ok(CmdResult::ok(ScrollPushResult { frames: s.frames.len(), last_delta, residual }))
}

#[derive(Debug, Clone, Serialize)]
pub struct ScrollFinishResult {
    pub image: ImageDto,
    pub deltas: Vec<usize>, pub skipped: Vec<usize>, pub stop_reason: String,
    pub copied: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved: Option<String>,
}

#[tauri::command]
pub fn cmd_capture_scroll_finish(
    state: State<'_, AppState>,
) -> Result<CmdResult<ScrollFinishResult>, String> {
    let mut s = state.scroll.lock().map_err(|e| e.to_string())?;
    if s.frames.is_empty() { return Ok(CmdResult::err("滚动会话里没有帧")); }
    let (out, report) = stitch_frames(&s.frames, &s.config).map_err(|e| e.to_string())?;
    s.last_result = Some(report.clone());
    s.active = false;
    Ok(CmdResult::ok(ScrollFinishResult {
        image: frame_to_dto(&out), deltas: report.deltas,
        skipped: report.skipped, stop_reason: report.stop_reason.to_string(),
        copied: false, saved: None,
    }))
}

// ---------------------------------------------------------------- 滚动捕获（Rust 主导，D2 核心）

#[derive(Debug, Deserialize)]
pub struct ScrollRunArgs {
    #[serde(default)]
    pub request_id: u64,
    pub x: f64, pub y: f64, pub w: f64, pub h: f64,
    /// 每次发几个滚轮单位（默认 3，必须保证实测 delta < ROI 高 - margin - band）
    pub clicks: Option<i32>,
    pub settle_ms: Option<u64>,
    pub max_height: Option<usize>,
    pub max_frames: Option<usize>,
    /// 前端 `window.scaleFactor()`，用于 CSS→物理像素换算
    pub scale: Option<f64>,
    /// 窗口左上角在屏幕上的物理坐标（`window.innerPosition()`）
    pub origin: Option<(i32, i32)>,
    /// 不传时保留旧调用的自动模式；用户可从独立操作条随时切换。
    pub mode: Option<crate::scroll_control::ScrollMode>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScrollProgress {
    pub request_id: u64,
    pub frames: usize, pub delta: usize, pub residual: f64, pub height: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScrollDone { pub request_id: u64, pub result: CmdResult<ScrollFinishResult> }

/// 起一个后台线程跑完整滚动循环：抓帧 → 发滚轮 → 等稳定 → 测位移 → 拼接。
/// 进度用 `kxy://scroll-progress` 推，结果用 `kxy://scroll-done` 推。
/// 全程不阻塞 UI；`cmd_capture_scroll_stop` 或 Esc 可提前收尾。
#[tauri::command]
pub async fn cmd_capture_scroll_run(
    app: AppHandle, state: State<'_, AppState>, args: ScrollRunArgs,
) -> Result<CmdResult<bool>, String> {
    let mut cfg = StitchConfig::default();
    if let Some(v) = args.max_height { cfg.max_height = v; }
    if let Some(v) = args.max_frames { cfg.max_frames = v; }
    cfg.validate().map_err(|e| e.to_string())?;
    let d = desktop()?;
    let desk = d.desktop_bounds().map_err(|e| e.to_string())?;
    let roi = crate::platform::css_rect_f64_to_physical(
        args.x, args.y, args.w, args.h, args.scale.unwrap_or(1.0),
        args.origin.unwrap_or((desk.x, desk.y)), desk,
    );
    if roi.h as usize <= cfg.margin + cfg.band {
        return Err(format!("滚动选区太矮，需要超过 {} 物理像素", cfg.margin + cfg.band));
    }
    let guard = state.begin_scroll()?;
    state.bump_ocr_epoch();
    // 先留住起始画面，再显示操作条，避免用户开始滚动后才取得第一帧。
    let first = d.grab(roi).map_err(|e| e.to_string())?;
    let initial = Stitcher::new(&first, cfg.clone()).map_err(|e| e.to_string())?;
    let preview = state.scroll_preview.clone();
    {
        let mut p = preview.lock().map_err(|_| "预览锁中毒")?;
        *p = crate::core::scroll_preview::ScrollPreview { request_id: args.request_id, ..Default::default() };
        p.update(&initial, true, 0);
    }
    let initial_height = (roi.h as usize).min(cfg.max_height);
    let stop = state.stop.clone();
    let status = state.scroll_status.clone();
    *status.lock().map_err(|_| "滚动状态锁中毒")? = crate::scroll_control::ScrollStatus {
        request_id: args.request_id,
        mode: args.mode.unwrap_or(crate::scroll_control::ScrollMode::Auto),
        frames: 1, height: initial_height,
        preview_revision: 1, preview_visible: true,
        ..Default::default()
    };
    crate::scroll_control::show(&app, roi)?;
    sync_ocr_capture_exclusion(&app);
    let settle = args.settle_ms.unwrap_or(260).clamp(80, 2000);
    let request_id = args.request_id;

    std::thread::spawn(move || {
        let done = |result: CmdResult<ScrollFinishResult>| {
            let _ = app.emit("kxy://scroll-done", ScrollDone { request_id, result });
        };
        // 在任何返回路径释放运行锁；事件发出前释放，允许收到结果后开始下一轮。
        let run = || -> Result<ScrollFinishResult, String> {
            let d = desktop()?;
            let mut last_hash = crate::platform::frame_hash(&first);
            let mut stitcher = initial;
            drop(first);
            let reason;
            let mut anomaly_streak = 0usize;
            let mut retry_in_place = false;
            let mut idle_steps = 0usize;
            let mut copied = false;
            let mut saved: Option<String> = None;
            let mut pace = ScrollPace::fast();
            {
                let mut s = status.lock().map_err(|_| "滚动状态锁中毒")?;
                s.frames = 1; s.height = stitcher.height(); s.hint.clear();
            }
            loop {
                let undo = {
                    let mut s = status.lock().map_err(|_| "滚动状态锁中毒")?;
                    std::mem::take(&mut s.undo_requested)
                };
                if undo && stitcher.undo_last() {
                    let revision = {
                        let mut p = preview.lock().map_err(|_| "预览锁中毒")?;
                        p.update(&stitcher, true, 0); p.revision
                    };
                    let mut s = status.lock().map_err(|_| "滚动状态锁中毒")?;
                    s.frames = stitcher.accepted_frames(); s.height = stitcher.height(); s.preview_revision = revision;
                    s.can_undo = stitcher.can_undo();
                    s.hint = "已撤回上一段，请向上滚到预览末尾，再继续向下接".into();
                    continue;
                }
                let want_ocr = {
                    let mut s = status.lock().map_err(|_| "滚动状态锁中毒")?;
                    std::mem::take(&mut s.ocr_requested)
                };
                if want_ocr {
                    let frame = stitcher.image();
                    let app_ocr = app.clone();
                    let status_ocr = status.clone();
                    let request_id = status.lock().map_err(|_| "滚动状态锁中毒")?.request_id;
                    std::thread::spawn(move || {
                        let hint = match publish_ocr(&app_ocr, &frame, Some(roi), request_id) {
                            Ok(None) => return,
                            Ok(Some(0)) => "未识别到文字".to_string(),
                            Ok(Some(n)) => format!("已识别 {n} 字，已复制"),
                            Err(error) => format!("识别失败，请重试：{error}"),
                        };
                        if let Ok(mut s) = status_ocr.lock() {
                            if s.request_id != request_id { return; }
                            s.ocr_running = false;
                            if !s.stopping {
                                s.hint = hint;
                                s.ocr_hint_until = Some(
                                    std::time::Instant::now() + std::time::Duration::from_millis(2600),
                                );
                            }
                        }
                    });
                }
                let is_cancelled = || -> Result<bool, String> {
                    if !stop.load(Ordering::SeqCst) {
                        return Ok(false);
                    }
                    Ok(status.lock().map_err(|_| "滚动状态锁中毒")?.cancelled)
                };
                let finishing = stop.load(Ordering::SeqCst);
                if is_cancelled()? {
                    app.state::<AppState>().bump_ocr_epoch();
                    reason = "cancelled";
                    break;
                }
                if !finishing && stitcher.is_done() {
                    let mut s = status.lock().map_err(|_| "滚动状态锁中毒")?;
                    s.mode = crate::scroll_control::ScrollMode::Manual;
                    s.hint = "达到截图上限，请检查预览后点复制；也可撤回上一段".into();
                    drop(s);
                    std::thread::sleep(std::time::Duration::from_millis(80));
                    continue;
                }
                let auto = status.lock().map_err(|_| "滚动状态锁中毒")?.mode
                    == crate::scroll_control::ScrollMode::Auto;
                if finishing {
                    // 完成前还要收下最后一次手动滚动，不能直接丢掉尚在稳定的末帧。
                    d.wait_stable_until(roi, &d, settle.min(200), Some(stop.as_ref())).map_err(|e| e.to_string())?;
                } else if auto {
                    // 滚轮打在当前光标上，不把鼠标拉回选区。光标离开选区或停在操作条上时先暂停。
                    let (px, py) = d.cursor_pos().map_err(|e| e.to_string())?;
                    let over_controls = ["scroll-control", "scroll-preview", "ocr"].iter().any(|label| app.get_webview_window(label).is_some_and(|w| {
                        if !w.is_visible().unwrap_or(false) { return false; }
                        match (w.outer_position(), w.outer_size()) {
                            (Ok(p), Ok(s)) => px >= p.x && py >= p.y
                                && px < p.x + s.width as i32 && py < p.y + s.height as i32,
                            _ => false,
                        }
                    }));
                    if over_controls || px < roi.x || py < roi.y
                        || px >= roi.x + roi.w as i32 || py >= roi.y + roi.h as i32 {
                        status.lock().map_err(|_| "滚动状态锁中毒")?.hint = "鼠标移回截图区域，继续自动滚动".into();
                        std::thread::sleep(std::time::Duration::from_millis(60));
                        continue;
                    }
                    if retry_in_place {
                        // 上一帧出现异常残差（可能是懒加载闪烁或平滑滚动未停稳），先原地复抓一次，不盲滚丢重叠。
                        std::thread::sleep(std::time::Duration::from_millis(140));
                        d.wait_stable_until(roi, &d, settle, Some(stop.as_ref())).map_err(|e| e.to_string())?;
                    } else {
                        d.scroll_wheel_at_cursor(pace.wheel).map_err(|e| e.to_string())?;
                        std::thread::sleep(std::time::Duration::from_millis(pace.interval_ms));
                        d.wait_stable_until(roi, &d, settle, Some(stop.as_ref())).map_err(|e| e.to_string())?;
                    }
                } else {
                    retry_in_place = false;
                    std::thread::sleep(std::time::Duration::from_millis(45));
                    if is_cancelled()? {
                        app.state::<AppState>().bump_ocr_epoch();
                        reason = "cancelled";
                        break;
                    }
                    let probe = d.grab(roi).map_err(|e| e.to_string())?;
                    if is_cancelled()? {
                        app.state::<AppState>().bump_ocr_epoch();
                        reason = "cancelled";
                        break;
                    }
                    if crate::platform::frame_hash(&probe) == last_hash { continue; }
                    d.wait_stable_until(roi, &d, settle.min(200), Some(stop.as_ref())).map_err(|e| e.to_string())?;
                }
                if is_cancelled()? {
                    app.state::<AppState>().bump_ocr_epoch();
                    reason = "cancelled";
                    break;
                }
                let cur = d.grab(roi).map_err(|e| e.to_string())?;
                let h = crate::platform::frame_hash(&cur);
                if !auto && h == last_hash && !finishing { continue; }
                last_hash = h;
                let capture_auto = status.lock().map_err(|_| "滚动状态锁中毒")?.mode
                    == crate::scroll_control::ScrollMode::Auto;
                let previous_height = stitcher.height();
                let was_aligning = stitcher.needs_alignment();
                // 运行中的零位移由此循环暂停处理，不能让拼接器自行关掉预览。
                let (delta, residual) = stitcher.push_manual(&cur).map_err(|e| e.to_string())?;
                // 只有自动滚出来的没接上才降速。自己滚得快，不连累后面的自动。
                if capture_auto { pace = pace.observe(residual, cfg.max_residual); }
                let will_retry_in_place = capture_auto && residual > cfg.max_residual && !finishing && !retry_in_place;
                if capture_auto && residual > cfg.max_residual && !finishing {
                    if !retry_in_place {
                        retry_in_place = true;
                    } else {
                        retry_in_place = false;
                        anomaly_streak += 1;
                    }
                } else {
                    retry_in_place = false;
                    anomaly_streak = 0;
                }
                let revision = if stitcher.height() > previous_height {
                    let fh = stitcher.last_footer_height();
                    let mut p = preview.lock().map_err(|_| "预览锁中毒")?;
                    p.update(&stitcher, fh > 0, previous_height.saturating_sub(fh));
                    Some(p.revision)
                } else { None };
                {
                    let mut s = status.lock().map_err(|_| "滚动状态锁中毒")?;
                    s.frames = stitcher.accepted_frames(); s.height = stitcher.height();
                    s.can_undo = stitcher.can_undo();
                    if let Some(revision) = revision { s.preview_revision = revision; }
                    let next_hint: Option<String> = if stitcher.needs_alignment() {
                        Some("已撤回上一段，请向上滚到预览末尾附近，再继续向下接".into())
                    } else if was_aligning {
                        Some("已回到接缝位置，可以慢慢向下继续截".into())
                    } else if residual > cfg.max_residual && !will_retry_in_place {
                        Some("这一段没接上，请往回滚一点，再慢慢向下".into())
                    } else {
                        None
                    };
                    if let Some(h) = next_hint {
                        s.ocr_hint_until = None;
                        s.hint = h;
                    } else if !s.ocr_hint_until.is_some_and(|t| std::time::Instant::now() < t) {
                        s.ocr_hint_until = None;
                        s.hint.clear();
                    }
                }
                let _ = app.emit("kxy://scroll-progress", ScrollProgress {
                    request_id, frames: stitcher.frames(), delta, residual, height: stitcher.height(),
                });
                if finishing {
                    let (cancelled, save, annotate) = {
                        let mut s = status.lock().map_err(|_| "滚动状态锁中毒")?;
                        if s.cancelled {
                            (true, false, false)
                        } else {
                            let save = s.save_requested;
                            let annotate = s.annotate_requested;
                            s.stopping = true;
                            s.hint = if save {
                                "正在保存…".into()
                            } else if annotate {
                                "正在进入标注…".into()
                            } else {
                                "正在复制到剪贴板…".into()
                            };
                            (false, save, annotate)
                        }
                    };
                    if cancelled {
                        app.state::<AppState>().bump_ocr_epoch();
                        reason = "cancelled";
                        break;
                    }
                    if annotate {
                        app.state::<AppState>().bump_ocr_epoch();
                        if let Some(ocr_win) = app.get_webview_window("ocr") {
                            let _ = ocr_win.hide();
                        }
                        reason = "annotate";
                        break;
                    }
                    if save {
                        match save_frame_to_pictures(&app, &stitcher.image()) {
                            Ok(path) => {
                                saved = Some(path.to_string_lossy().into_owned());
                                reason = "user_stop";
                                break;
                            }
                            Err(error) => {
                                let mut s = status.lock().map_err(|_| "滚动状态锁中毒")?;
                                s.mode = crate::scroll_control::ScrollMode::Manual;
                                s.stopping = false;
                                s.save_requested = false;
                                s.hint = format!("保存失败，请重试：{error}");
                                stop.store(false, Ordering::SeqCst);
                                continue;
                            }
                        }
                    }
                    app.state::<AppState>().clipboard_epoch.fetch_add(1, Ordering::SeqCst);
                    match copy_scroll_frame(&stitcher.image()) {
                        Ok(()) => { copied = true; reason = "user_stop"; break; }
                        Err(error) => {
                            let mut s = status.lock().map_err(|_| "滚动状态锁中毒")?;
                            s.mode = crate::scroll_control::ScrollMode::Manual;
                            s.stopping = false;
                            s.save_requested = false;
                            s.hint = format!("复制失败，请重试：{error}");
                            stop.store(false, Ordering::SeqCst);
                            continue;
                        }
                    }
                }
                idle_steps = if capture_auto && stitcher.height() == previous_height && residual <= cfg.max_residual {
                    idle_steps + 1
                } else { 0 };
                if capture_auto && (anomaly_streak >= 2 || idle_steps >= 8) {
                    let mut s = status.lock().map_err(|_| "滚动状态锁中毒")?;
                    s.mode = crate::scroll_control::ScrollMode::Manual;
                    s.hint = if anomaly_streak >= 2 { "自动滚动已暂停：没接上，请往回滚一点再继续" }
                        else { "自动滚动已暂停：画面没有继续向下，请检查预览后点复制或保存" }.into();
                    idle_steps = 0; anomaly_streak = 0; retry_in_place = false;
                }
            }
            if reason == "cancelled" {
                return Ok(ScrollFinishResult {
                    image: ImageDto { w: 1, h: 1, rgb_base64: "AAAA".into() },
                    deltas: Vec::new(),
                    skipped: Vec::new(),
                    stop_reason: reason.into(),
                    copied: false,
                    saved: None,
                });
            }
            let (out, report) = stitcher.finish();
            Ok(ScrollFinishResult {
                image: frame_to_dto(&out), deltas: report.deltas,
                skipped: report.skipped, stop_reason: reason.into(),
                copied, saved,
            })
        };
        let result = run();
        crate::scroll_control::close(&app);
        if let Ok(mut p) = preview.lock() { *p = Default::default(); }
        drop(guard);
        sync_ocr_capture_exclusion(&app);
        done(match result { Ok(r) => CmdResult::ok(r), Err(e) => CmdResult::err(e) });
    });

    Ok(CmdResult::ok(true))
}

#[tauri::command]
pub fn cmd_capture_scroll_stop(state: State<'_, AppState>) -> Result<CmdResult<bool>, String> {
    state.stop.store(true, Ordering::SeqCst);
    if let Ok(mut s) = state.scroll_status.lock() { s.stopping = true; }
    Ok(CmdResult::ok(true))
}

#[tauri::command]
pub fn cmd_capture_scroll_status(state: State<'_, AppState>) -> Result<CmdResult<crate::scroll_control::ScrollStatus>, String> {
    Ok(CmdResult::ok(state.scroll_status.lock().map_err(|_| "滚动状态锁中毒")?.clone()))
}

#[derive(Serialize)]
pub struct ScrollPreviewDto {
    request_id: u64, revision: u64, epoch: u64,
    source_width: usize, source_height: usize, seam: usize,
    offset: usize, total_height: usize, image: ImageDto,
}

#[tauri::command]
pub fn cmd_capture_scroll_preview(state: State<'_, AppState>, request_id: u64,
    revision: u64, epoch: u64, height: usize,
) -> Result<CmdResult<Option<ScrollPreviewDto>>, String> {
    let p = state.scroll_preview.lock().map_err(|_| "预览锁中毒")?;
    if p.request_id != request_id { return Err("本次预览已结束".into()); }
    if p.revision == revision { return Ok(CmdResult::ok(None)); }
    let data = p.slice(epoch, height).map(|(offset, image)| ScrollPreviewDto {
        request_id, revision: p.revision, epoch: p.epoch,
        source_width: p.source_width, source_height: p.source_height, seam: p.seam,
        offset, total_height: p.image.as_ref().map_or(0, |f| f.h), image: frame_to_dto(&image),
    });
    Ok(CmdResult::ok(data))
}

#[tauri::command]
pub fn cmd_capture_scroll_control(
    app: AppHandle, state: State<'_, AppState>, request_id: u64, action: String,
) -> Result<CmdResult<bool>, String> {
    let mut s = state.scroll_status.lock().map_err(|_| "滚动状态锁中毒")?;
    if !state.is_scroll_running() || s.request_id != request_id { return Err("这次长截图已经结束".into()); }
    if s.stopping { return Ok(CmdResult::ok(false)); }
    match action.as_str() {
        "manual" => { s.mode = crate::scroll_control::ScrollMode::Manual; s.hint.clear(); }
        "auto" => { s.mode = crate::scroll_control::ScrollMode::Auto; s.hint.clear(); }
        "save" => {
            s.save_requested = true;
            s.annotate_requested = false;
            s.cancelled = false;
            s.stopping = true;
            s.hint = "正在保存…".into();
            state.stop.store(true, Ordering::SeqCst);
        }
        "annotate" => {
            state.bump_ocr_epoch();
            s.annotate_requested = true;
            s.save_requested = false;
            s.cancelled = false;
            s.stopping = true;
            s.hint = "正在进入标注…".into();
            state.stop.store(true, Ordering::SeqCst);
        }
        "undo" => {
            if !s.can_undo { return Err("还没有可撤回的拼接段".into()); }
            s.mode = crate::scroll_control::ScrollMode::Manual;
            s.undo_requested = true;
            s.can_undo = false;
            s.hint = "正在撤回上一段…".into();
        }
        "ocr" => {
            if s.ocr_running { return Ok(CmdResult::ok(false)); }
            s.ocr_requested = true;
            s.ocr_running = true;
            s.hint = "正在识别…".into();
        }
        "preview" => {
            let window = app.get_webview_window("scroll-preview").ok_or("预览窗口不存在")?;
            let was_visible = s.preview_visible;
            s.preview_visible = !was_visible;
            drop(s);
            if let Err(e) = if was_visible { window.hide() } else { window.show() } {
                if let Ok(mut revert) = state.scroll_status.lock() {
                    revert.preview_visible = was_visible;
                }
                return Err(e.to_string());
            }
            return Ok(CmdResult::ok(true));
        }
        "finish" | "cancel" => {
            if action == "cancel" {
                state.bump_ocr_epoch();
            }
            s.annotate_requested = false;
            if action == "finish" {
                s.save_requested = false;
                s.hint = "正在复制到剪贴板…".into();
            }
            s.cancelled = action == "cancel";
            s.stopping = true;
            state.stop.store(true, Ordering::SeqCst);
        }
        _ => return Err("未知的长截图操作".into()),
    }
    drop(s);
    if action == "cancel" {
        crate::scroll_control::hide(&app);
        app.emit("kxy://hotkey", crate::hotkey::HotkeyEvent {
            action: "cancel", key: "scroll-control".into(), snapshot_id: None,
        }).map_err(|e| e.to_string())?;
    }
    Ok(CmdResult::ok(true))
}

/// 临时抓屏显隐与结束共用同一套原生处理，统一恢复显示器原点。
#[tauri::command]
pub fn cmd_overlay_visible(app: AppHandle, visible: bool) -> Result<CmdResult<bool>, String> {
    if !visible { crate::hotkey::enable_cancel(&app)?; }
    crate::hotkey::set_overlay_visible(&app, visible)?;
    Ok(CmdResult::ok(true))
}

/// 用户已完成/取消截图后释放会话专用快捷键。
#[tauri::command]
pub fn cmd_capture_end(app: AppHandle, state: State<'_, AppState>) -> Result<CmdResult<bool>, String> {
    state.bump_ocr_epoch();
    if state.is_scroll_running() {
        if let Ok(mut s) = state.scroll_status.lock() { s.cancelled = true; }
    }
    state.stop.store(true, Ordering::SeqCst);
    crate::scroll_control::hide(&app);
    crate::hotkey::hide_overlay(&app);
    *state.snapshot.lock().map_err(|_| "定格帧锁中毒")? = None;
    Ok(CmdResult::ok(true))
}

/// 直接把一组帧交给 core 算法（测试/联调用，不依赖 OS 抓屏）。
#[derive(Debug, Deserialize)]
pub struct StitchArgs { pub frames: Vec<ImageDto>, pub config: Option<StitchConfigDto> }

#[derive(Debug, Deserialize)]
pub struct StitchConfigDto {
    pub band: Option<usize>, pub margin: Option<usize>, pub max_residual: Option<f64>,
    pub max_height: Option<usize>, pub max_frames: Option<usize>, pub min_delta: Option<usize>,
}
impl StitchConfigDto {
    fn apply(self, c: &mut StitchConfig) {
        if let Some(v) = self.band { c.band = v; }
        if let Some(v) = self.margin { c.margin = v; }
        if let Some(v) = self.max_residual { c.max_residual = v; }
        if let Some(v) = self.max_height { c.max_height = v; }
        if let Some(v) = self.max_frames { c.max_frames = v; }
        if let Some(v) = self.min_delta { c.min_delta = v; }
    }
}

#[tauri::command]
pub fn cmd_stitch_frames(args: StitchArgs) -> Result<CmdResult<ScrollFinishResult>, String> {
    let frames: Vec<Frame> = args.frames.iter()
        .map(dto_to_frame).collect::<Result<Vec<_>, _>>()?;
    let mut cfg = StitchConfig::default();
    if let Some(c) = args.config { c.apply(&mut cfg); }
    let (out, report) = stitch_frames(&frames, &cfg).map_err(|e| e.to_string())?;
    Ok(CmdResult::ok(ScrollFinishResult {
        image: frame_to_dto(&out), deltas: report.deltas,
        skipped: report.skipped, stop_reason: report.stop_reason.to_string(),
        copied: false, saved: None,
    }))
}

// ---------------------------------------------------------------- 取色 / 输出 / 贴图

#[derive(Debug, Deserialize)]
pub struct PickColorArgs {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    #[serde(default)]
    pub copy: bool,
    #[serde(default)]
    pub format: Option<String>,
}
#[derive(Debug, Serialize)]
pub struct PickColorResult { pub hex: String, pub rgb: String, pub text: String }

#[tauri::command]
pub fn cmd_pick_color(
    app: AppHandle, state: State<'_, AppState>, args: PickColorArgs,
) -> Result<CmdResult<PickColorResult>, String> {
    let c = Rgb(args.r, args.g, args.b);
    let hex = c.hex();
    let rgb = c.rgb_string();
    if args.copy {
        let picked = if matches!(args.format.as_deref(), Some("rgb")) { &rgb } else { &hex };
        state.bump_clipboard_epoch();
        desktop()?.set_text(picked).map_err(|e| e.to_string())?;
        set_tray_tooltip(&app, &format!("已复制 {picked}"));
    }
    Ok(CmdResult::ok(PickColorResult {
        hex, rgb, text: c.contrasting_text().to_string(),
    }))
}

/// 统一输出：静止截图与滚动长截图都走这里。
#[derive(Debug, Deserialize)]
pub struct OutputArgs { pub spec: String, pub image: ImageDto }
#[derive(Debug, Serialize)]
pub struct OutputResult { pub targets: Vec<String>, pub expanded: Vec<String> }

fn save_file_name() -> String {
    #[cfg(windows)]
    {
        crate::platform::win_share::save_stamp_name()
    }
    #[cfg(not(windows))]
    {
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        format!("KYX_{n}.png")
    }
}

fn save_frame_to_pictures(app: &AppHandle, frame: &Frame) -> Result<std::path::PathBuf, String> {
    use std::io::Write;
    let dir = crate::settings_cmd::resolve_save_dir(app)?;
    let bytes = encode_png_bytes(frame)?;
    let base = save_file_name();
    let stem = std::path::Path::new(&base)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "KYX".into());
    for i in 1u32.. {
        let cand = if i == 1 { dir.join(&base) } else { dir.join(format!("{stem}_{i}.png")) };
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&cand) {
            Ok(mut f) => {
                f.write_all(&bytes).map_err(|e| format!("写 PNG 失败：{e}"))?;
                return Ok(cand);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("写 PNG 失败：{e}")),
        }
    }
    Err("无法分配可用的保存文件名".into())
}

/// 保存截图到用户设置的文件夹（未设置时是系统图片目录下的 KYX）。
#[tauri::command]
pub async fn cmd_save_image(app: AppHandle, args: ImageDto) -> Result<CmdResult<String>, String> {
    let frame = dto_to_frame(&args)?;
    let path = tauri::async_runtime::spawn_blocking(move || save_frame_to_pictures(&app, &frame))
        .await
        .map_err(|e| format!("保存图片任务中断：{e}"))??;
    Ok(CmdResult::ok(path.to_string_lossy().into_owned()))
}

#[tauri::command]
pub async fn cmd_output(
    app: AppHandle, state: State<'_, AppState>, args: OutputArgs,
) -> Result<CmdResult<OutputResult>, String> {
    let f = dto_to_frame(&args.image)?;
    if args.spec.eq_ignore_ascii_case("clip-split") {
        let parts = split_vertical(&f, SHARE_MAX_H, 0);
        if parts.is_empty() {
            return Ok(CmdResult::err("没有可分段的图像"));
        }
        state.bump_clipboard_epoch();
        #[cfg(windows)]
        {
            if let Err(e) = crate::platform::win_share::set_images(&parts) {
                eprintln!("分段增强剪贴板失败，回退第一张位图：{e}");
                desktop()?.set_image(&parts[0]).map_err(|e| e.to_string())?;
            }
        }
        #[cfg(not(windows))]
        desktop()?.set_image(&parts[0]).map_err(|e| e.to_string())?;
        return Ok(CmdResult::ok(OutputResult {
            targets: vec![format!("clipboard-split:{}", parts.len())],
            expanded: vec![],
        }));
    }
    let plan = OutputPlan::parse(&args.spec).map_err(|e| e.to_string())?;
    let mut targets = Vec::new();
    let expanded = Vec::new();

    for t in &plan.targets {
        match t {
            OutputTarget::Clipboard => {
                state.bump_clipboard_epoch();
                desktop()?.set_image(&f).map_err(|e| e.to_string())?;
                targets.push("clipboard".into());
            }
            OutputTarget::Pin => {
                cmd_pin(app.clone(), state.clone(), args.image.clone()).await?;
                targets.push("pin".into());
            }
            OutputTarget::File(_) => {
                return Ok(CmdResult::err("请用保存按钮；输出路由不再接受任意路径"));
            }
            OutputTarget::Exec { .. } => {
                return Ok(CmdResult::err("外部命令输出已关闭"));
            }
        }
    }
    Ok(CmdResult::ok(OutputResult { targets, expanded }))
}

#[derive(Debug, Serialize)]
pub struct OcrResult { pub text: String, pub segments: u32 }

fn recognize_frame_sync(frame: &Frame) -> Result<(String, u32), String> {
    #[cfg(windows)]
    {
        crate::platform::win_ocr::recognize(frame).map_err(|e| e.to_string())
    }
    #[cfg(not(windows))]
    {
        let _ = frame;
        Err("当前系统未接入本地识别".into())
    }
}

fn store_and_show_ocr(
    app: &AppHandle,
    state: &AppState,
    text: &str,
    start_clip_epoch: u64,
    avoid: Option<Rect>,
    want_focus: bool,
) -> Result<usize, String> {
    let n = text.trim().chars().filter(|c| !c.is_whitespace()).count();
    if n == 0 {
        return Ok(0);
    }
    if state.clipboard_epoch.load(Ordering::SeqCst) == start_clip_epoch {
        state.bump_clipboard_epoch();
        desktop()?.set_text(text).map_err(|e| e.to_string())?;
    }
    {
        let mut slot = state.ocr_text.lock().map_err(|e| e.to_string())?;
        *slot = Some(text.to_string());
    }
    show_ocr_window_ex(app, avoid, want_focus)?;
    Ok(n)
}

/// 按需识别选区文字。有字时先写入剪贴板，再打开结果小窗。若识别途中会话已取消/切换则丢弃。
#[tauri::command]
pub async fn cmd_ocr(
    app: AppHandle, state: State<'_, AppState>, args: ImageDto,
) -> Result<CmdResult<OcrResult>, String> {
    let start_ocr_epoch = state.ocr_epoch.load(Ordering::SeqCst);
    let start_clip_epoch = state.clipboard_epoch.load(Ordering::SeqCst);
    let frame = dto_to_frame(&args)?;
    let (text, segments) = tauri::async_runtime::spawn_blocking(move || recognize_frame_sync(&frame))
        .await
        .map_err(|e| format!("识别任务中断：{e}"))??;
    if state.ocr_epoch.load(Ordering::SeqCst) != start_ocr_epoch {
        return Ok(CmdResult::ok(OcrResult { text: String::new(), segments }));
    }
    if store_and_show_ocr(&app, &state, &text, start_clip_epoch, None, true)? == 0 {
        return Ok(CmdResult::ok(OcrResult { text: String::new(), segments }));
    }
    Ok(CmdResult::ok(OcrResult { text, segments }))
}

fn show_ocr_window_ex(app: &AppHandle, avoid: Option<Rect>, want_focus: bool) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("ocr") {
        let _ = win.unminimize();
        sync_ocr_capture_exclusion(app);
        if let Some(roi) = avoid {
            place_ocr_beside(app, &win, roi);
        } else {
            place_ocr_window(app, &win);
        }
        win.show().map_err(|e| format!("显示识别窗口失败：{e}"))?;
        if want_focus {
            let _ = win.set_focus();
        }
        win.emit("kxy://ocr-update", ()).map_err(|e| format!("刷新识别窗口失败：{e}"))?;
        return Ok(());
    }
    let win = WebviewWindowBuilder::new(app, "ocr", WebviewUrl::App("ocr.html".into()))
        .title("KYX · 识别文字")
        .inner_size(460.0, 480.0)
        .min_inner_size(320.0, 240.0)
        .visible(false)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(false)
        .resizable(true)
        .focused(want_focus)
        .build()
        .map_err(|e| format!("创建识别窗口失败：{e}"))?;
    sync_ocr_capture_exclusion(app);
    if let Some(roi) = avoid {
        place_ocr_beside(app, &win, roi);
    } else {
        place_ocr_window(app, &win);
    }
    win.show().map_err(|e| format!("显示识别窗口失败：{e}"))?;
    if want_focus {
        let _ = win.set_focus();
    }
    Ok(())
}

/// 长截图进行时，结果窗不进入画面，结束后再恢复。和「写剪贴板」分开关，避免互相盖住。
fn sync_ocr_capture_exclusion(app: &AppHandle) {
    static EXCLUSION: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _hold = EXCLUSION.lock().unwrap_or_else(|e| e.into_inner());
    let running = app.try_state::<AppState>().is_some_and(|state| state.is_scroll_running());
    if let Some(win) = app.get_webview_window("ocr") {
        let _ = win.set_content_protected(running);
    }
}

/// 识别一张图：有字就打开结果窗。会话已结束、取消、转标注或剪贴板已更新时不覆盖。
fn publish_ocr(
    app: &AppHandle, frame: &Frame, avoid: Option<Rect>, request_id: u64,
) -> Result<Option<usize>, String> {
    #[cfg(not(windows))]
    {
        let _ = (app, frame, avoid, request_id);
        return Err("当前系统未接入本地识别".into());
    }
    #[cfg(windows)]
    {
        let state = app.state::<AppState>();
        let start_ocr_epoch = state.ocr_epoch.load(Ordering::SeqCst);
        let start_clip_epoch = state.clipboard_epoch.load(Ordering::SeqCst);
        let (text, _) = crate::platform::win_ocr::recognize(frame).map_err(|e| e.to_string())?;
        if !state.is_scroll_running() || state.ocr_epoch.load(Ordering::SeqCst) != start_ocr_epoch {
            return Ok(None);
        }
        let still_active = state
            .scroll_status
            .lock()
            .map(|s| s.request_id == request_id && !s.cancelled && !s.annotate_requested && !s.stopping)
            .unwrap_or(false);
        if !still_active {
            return Ok(None);
        }
        let n = store_and_show_ocr(app, &state, &text, start_clip_epoch, avoid, avoid.is_none())?;
        Ok(Some(n))
    }
}

fn ensure_window_on_monitor(win: &tauri::WebviewWindow, monitor: &tauri::Monitor) {
    let same = win
        .current_monitor()
        .ok()
        .flatten()
        .is_some_and(|cm| cm.position() == monitor.position());
    if !same {
        let area = monitor.work_area();
        let _ = win.set_position(tauri::PhysicalPosition::new(area.position.x, area.position.y));
    }
}

/// 新开的结果窗放到鼠标所在的那块屏幕中间。找不到屏幕时再居中到主屏。
fn place_ocr_window(app: &AppHandle, win: &tauri::WebviewWindow) {
    let placed = (|| -> Result<(), ()> {
        let (x, y) = desktop().map_err(|_| ())?.cursor_pos().map_err(|_| ())?;
        let monitor = app.monitor_from_point(x as f64, y as f64).map_err(|_| ())?.ok_or(())?;
        ensure_window_on_monitor(win, &monitor);
        let area = monitor.work_area();
        let scale = monitor.scale_factor().max(1.0);
        let actual = win.outer_size().ok().filter(|s| s.width > 0 && s.height > 0);
        let width = actual.map_or_else(|| (460.0 * scale).round() as i32, |s| s.width as i32);
        let height = actual.map_or_else(|| (480.0 * scale).round() as i32, |s| s.height as i32);
        let px = area.position.x + ((area.size.width as i32 - width) / 2).max(0);
        let py = area.position.y + ((area.size.height as i32 - height) / 2).max(0);
        win.set_position(tauri::PhysicalPosition::new(px, py)).map_err(|_| ())?;
        Ok(())
    })();
    if placed.is_err() {
        let _ = win.center();
    }
}

fn clamp_ocr_y(roi_y: i32, area_y: i32, area_h: i32, win_h: i32, gap: i32) -> i32 {
    let min_y = area_y + gap;
    let bottom = area_y + area_h - gap;
    let max_y = (bottom - win_h).max(min_y);
    let clamped = roi_y.clamp(min_y, max_y);
    let hard_max = (area_y + area_h - win_h).max(area_y);
    clamped.min(hard_max)
}

/// 长截图的结果窗尽量同时躲开选区和已截预览窗。
fn place_ocr_beside(app: &AppHandle, win: &tauri::WebviewWindow, roi: Rect) {
    let Ok(Some(monitor)) = app.monitor_from_point(
        roi.x as f64 + roi.w as f64 / 2.0,
        roi.y as f64 + roi.h as f64 / 2.0,
    ) else {
        place_ocr_window(app, win);
        return;
    };
    ensure_window_on_monitor(win, &monitor);
    let area = monitor.work_area();
    let scale = monitor.scale_factor().max(1.0);
    let actual = win.outer_size().ok().filter(|s| s.width > 0 && s.height > 0);
    let width = actual.map_or_else(|| (460.0 * scale).round() as i32, |s| s.width as i32);
    let height = actual.map_or_else(|| (480.0 * scale).round() as i32, |s| s.height as i32);
    let gap = (8.0 * scale).round().max(1.0) as i32;
    let left_limit = area.position.x + gap;
    let right_limit = area.position.x + area.size.width as i32 - gap;

    let preview_rect = app.get_webview_window("scroll-preview").and_then(|pw| {
        if !pw.is_visible().unwrap_or(false) { return None; }
        let p = pw.outer_position().ok()?;
        let s = pw.outer_size().ok()?;
        Some(Rect::new(p.x, p.y, s.width, s.height))
    });

    let roi_right = roi.x + roi.w as i32;
    let preview_on_right = preview_rect.is_some_and(|pr| pr.x >= roi.x + roi.w as i32 / 2);
    let preview_on_left = preview_rect.is_some_and(|pr| pr.x + pr.w as i32 <= roi.x + roi.w as i32 / 2);

    let cand_left = roi.x - gap - width;
    let cand_right = roi_right + gap;
    let after_right_preview = preview_rect
        .filter(|_| preview_on_right)
        .map(|pr| pr.x + pr.w as i32 + gap);
    let before_left_preview = preview_rect
        .filter(|_| preview_on_left)
        .map(|pr| pr.x - gap - width);

    let x = if preview_on_right && cand_left >= left_limit {
        // 预览在右侧时优先把识别窗放左侧，左右分列互不遮挡
        cand_left
    } else if !preview_on_right && cand_right + width <= right_limit {
        cand_right
    } else if let Some(rx) = after_right_preview.filter(|&rx| rx + width <= right_limit) {
        rx
    } else if cand_left >= left_limit && !preview_on_left {
        cand_left
    } else if let Some(lx) = before_left_preview.filter(|&lx| lx >= left_limit) {
        lx
    } else if cand_right + width <= right_limit {
        cand_right
    } else if cand_left >= left_limit {
        cand_left
    } else {
        (right_limit - width).max(left_limit)
    };

    let y = clamp_ocr_y(roi.y, area.position.y, area.size.height as i32, height, gap);
    if win.set_position(tauri::PhysicalPosition::new(x, y)).is_err() {
        place_ocr_window(app, win);
    }
}

#[tauri::command]
pub fn cmd_ocr_get(state: State<'_, AppState>) -> Result<CmdResult<String>, String> {
    let text = state.ocr_text.lock().map_err(|e| e.to_string())?;
    match text.as_ref() {
        Some(t) => Ok(CmdResult::ok(t.clone())),
        None => Ok(CmdResult::err("没有识别文字")),
    }
}

#[tauri::command]
pub fn cmd_ocr_copy(state: State<'_, AppState>, text: String) -> Result<CmdResult<bool>, String> {
    state.bump_clipboard_epoch();
    desktop()?.set_text(&text).map_err(|e| e.to_string())?;
    Ok(CmdResult::ok(true))
}

const MAX_PINS: usize = 24;

pub struct TrayPinMenu {
    pub unpassthrough: tauri::menu::MenuItem<tauri::Wry>,
    pub close_all: tauri::menu::MenuItem<tauri::Wry>,
}

pub fn is_pin_label(label: &str) -> bool {
    label == "pin" || label.starts_with("pin-")
}

#[derive(Debug, Clone, Serialize)]
pub struct PinDataDto {
    pub w: u32,
    pub h: u32,
    pub rgb_base64: String,
    pub opacity: f64,
    pub passthrough: bool,
}

pub fn sync_tray_pin_menu(app: &AppHandle) {
    let Some(state) = app.try_state::<AppState>() else { return };
    let (total, passthrough) = {
        let Ok(pins) = state.pins.lock() else { return };
        (pins.len(), pins.values().filter(|p| p.passthrough).count())
    };
    let Some(menu) = app.try_state::<TrayPinMenu>() else { return };
    if passthrough > 0 {
        let _ = menu.unpassthrough.set_text(format!("取消贴图穿透 ({passthrough})"));
        let _ = menu.unpassthrough.set_enabled(true);
    } else {
        let _ = menu.unpassthrough.set_text("取消贴图穿透");
        let _ = menu.unpassthrough.set_enabled(false);
    }
    if total > 0 {
        let _ = menu.close_all.set_text(format!("关闭全部贴图 ({total})"));
        let _ = menu.close_all.set_enabled(true);
    } else {
        let _ = menu.close_all.set_text("关闭全部贴图");
        let _ = menu.close_all.set_enabled(false);
    }
}

pub fn remove_pin_state(app: &AppHandle, label: &str) {
    if let Some(state) = app.try_state::<AppState>() {
        if let Ok(mut pins) = state.pins.lock() {
            pins.remove(label);
        }
    }
    sync_tray_pin_menu(app);
}

pub fn restore_pin_passthrough(app: &AppHandle) {
    let labels: Vec<String> = {
        let Some(state) = app.try_state::<AppState>() else { return };
        let Ok(mut pins) = state.pins.lock() else { return };
        pins.iter_mut()
            .filter_map(|(label, entry)| {
                if entry.passthrough {
                    entry.passthrough = false;
                    Some(label.clone())
                } else {
                    None
                }
            })
            .collect()
    };
    for label in labels {
        if let Some(win) = app.get_webview_window(&label) {
            let _ = win.set_ignore_cursor_events(false);
            let _ = win.emit("kxy://pin-notice", "已恢复贴图操作");
        }
    }
    sync_tray_pin_menu(app);
    set_tray_tooltip(app, "已恢复所有贴图鼠标操作");
}

pub fn close_all_pins(app: &AppHandle) {
    let windows: Vec<_> = app
        .webview_windows()
        .into_iter()
        .filter(|(label, _)| is_pin_label(label))
        .map(|(_, win)| win)
        .collect();
    for win in windows {
        let _ = win.close();
    }
    if let Some(state) = app.try_state::<AppState>() {
        if let Ok(mut pins) = state.pins.lock() {
            pins.clear();
        }
    }
    sync_tray_pin_menu(app);
}

fn place_pin_window(app: &AppHandle, win: &tauri::WebviewWindow, img_w: usize, img_h: usize) {
    let cursor_mon = desktop()
        .ok()
        .and_then(|d| d.cursor_pos().ok())
        .and_then(|(x, y)| app.monitor_from_point(x as f64, y as f64).ok().flatten());
    let monitor = cursor_mon.or_else(|| app.primary_monitor().ok().flatten());
    if let Some(m) = monitor {
        let scale = m.scale_factor().max(1.0);
        let area = m.work_area();
        let max_w = ((area.size.width as f64) * 0.9).round().max(64.0);
        let max_h = ((area.size.height as f64) * 0.9).round().max(64.0);
        let fit = (max_w / img_w.max(1) as f64)
            .min(max_h / img_h.max(1) as f64)
            .min(1.0);
        let min_w = (112.0 * scale).round() as u32;
        let min_h = (64.0 * scale).round() as u32;
        let pw = ((img_w as f64 * fit).round() as u32).max(min_w).min(area.size.width.max(1));
        let ph = ((img_h as f64 * fit).round() as u32).max(min_h).min(area.size.height.max(1));
        let occupied: Vec<(i32, i32, i32, i32)> = app
            .webview_windows()
            .into_iter()
            .filter(|(label, w)| {
                is_pin_label(label) && label != win.label() && w.is_visible().unwrap_or(false)
            })
            .filter_map(|(_, w)| {
                let p = w.outer_position().ok()?;
                let s = w.outer_size().ok()?;
                Some((p.x, p.y, s.width as i32, s.height as i32))
            })
            .collect();
        let (px, py) = cascade_pin_origin(
            area.position.x,
            area.position.y,
            area.size.width as i32,
            area.size.height as i32,
            pw as i32,
            ph as i32,
            &occupied,
            (28.0 * scale).round() as i32,
        );
        // 先跨屏定位完成 WM_DPICHANGED，再设物理像素大小，防止副屏缩水
        let _ = win.set_position(tauri::PhysicalPosition::new(px, py));
        let _ = win.set_size(tauri::PhysicalSize::new(pw, ph));
        if win.outer_position().ok() != Some(tauri::PhysicalPosition::new(px, py)) {
            let _ = win.set_position(tauri::PhysicalPosition::new(px, py));
        }
    } else {
        let _ = win.set_size(tauri::PhysicalSize::new(img_w.max(112) as u32, img_h.max(64) as u32));
    }
}

/// 新建一张置顶贴图窗口（支持多张并存，按 1:1 物理像素展示）。
#[tauri::command]
pub async fn cmd_pin(
    app: AppHandle, state: State<'_, AppState>, args: ImageDto,
) -> Result<CmdResult<bool>, String> {
    let f = dto_to_frame(&args)?;
    let (w, h) = (f.w, f.h);
    let label = {
        let mut pins = state.pins.lock().map_err(|e| e.to_string())?;
        pins.retain(|lbl, _| app.get_webview_window(lbl).is_some());
        if pins.len() >= MAX_PINS {
            return Ok(CmdResult::err(format!("同时最多保留 {MAX_PINS} 张贴图，请先关闭不用的贴图")));
        }
        let seq = state.pin_sequence.fetch_add(1, Ordering::SeqCst) + 1;
        let lbl = format!("pin-{seq}");
        pins.insert(lbl.clone(), PinEntry { frame: f, opacity: 1.0, passthrough: false });
        lbl
    };
    let win = match WebviewWindowBuilder::new(&app, &label, WebviewUrl::App("pin.html".into()))
        .title("KYX · 贴图")
        .inner_size(240.0, 160.0)
        .visible(false)
        .transparent(true)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(true)
        .build()
    {
        Ok(win) => win,
        Err(e) => {
            if let Ok(mut pins) = state.pins.lock() {
                pins.remove(&label);
            }
            return Err(format!("创建贴图窗口失败：{e}"));
        }
    };
    place_pin_window(&app, &win, w, h);
    let _ = win.show();
    let _ = win.set_focus();
    sync_tray_pin_menu(&app);
    Ok(CmdResult::ok(true))
}

#[tauri::command]
pub fn cmd_pin_get(
    window: tauri::WebviewWindow, state: State<'_, AppState>,
) -> Result<CmdResult<PinDataDto>, String> {
    let pins = state.pins.lock().map_err(|e| e.to_string())?;
    match pins.get(window.label()) {
        Some(entry) => Ok(CmdResult::ok(PinDataDto {
            w: entry.frame.w as u32,
            h: entry.frame.h as u32,
            rgb_base64: b64::enc(&entry.frame.rgb),
            opacity: entry.opacity,
            passthrough: entry.passthrough,
        })),
        None => Ok(CmdResult::err("没有贴图内容")),
    }
}

#[tauri::command]
pub fn cmd_pin_set_opacity(
    window: tauri::WebviewWindow, state: State<'_, AppState>, opacity: f64,
) -> Result<CmdResult<f64>, String> {
    let clamped = clamp_pin_opacity(opacity);
    let mut pins = state.pins.lock().map_err(|e| e.to_string())?;
    let entry = pins.get_mut(window.label()).ok_or("贴图不存在")?;
    entry.opacity = clamped;
    Ok(CmdResult::ok(clamped))
}

fn pin_frame_and_rect(app: &AppHandle, label: &str) -> Result<(Frame, Option<Rect>), String> {
    let state = app.state::<AppState>();
    let frame = {
        let pins = state.pins.lock().map_err(|e| e.to_string())?;
        pins.get(label).ok_or("贴图不存在")?.frame.clone()
    };
    let rect = app.get_webview_window(label).and_then(|win| {
        let pos = win.outer_position().ok()?;
        let size = win.outer_size().ok()?;
        Some(Rect::new(pos.x, pos.y, size.width, size.height))
    });
    Ok((frame, rect))
}

fn notify_pin(app: &AppHandle, label: &str, msg: &str) {
    if let Some(win) = app.get_webview_window(label) {
        let _ = win.emit("kxy://pin-notice", msg);
    }
}

fn folder_name_label(path: &std::path::Path) -> String {
    path.parent()
        .and_then(|p| p.file_name())
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "指定文件夹".into())
}

fn pin_copy_by_label(app: &AppHandle, label: &str) -> Result<(), String> {
    let (frame, _) = pin_frame_and_rect(app, label)?;
    let state = app.state::<AppState>();
    state.bump_clipboard_epoch();
    desktop()?.set_image(&frame).map_err(|e| e.to_string())?;
    notify_pin(app, label, "已复制图像");
    set_tray_tooltip(app, "已复制贴图图像");
    Ok(())
}

async fn pin_save_by_label(app: AppHandle, label: String) -> Result<(), String> {
    let (frame, _) = pin_frame_and_rect(&app, &label)?;
    let app_bg = app.clone();
    let path = tauri::async_runtime::spawn_blocking(move || save_frame_to_pictures(&app_bg, &frame))
        .await
        .map_err(|e| format!("保存图片任务中断：{e}"))??;
    let folder = folder_name_label(&path);
    let msg = format!("已保存到 {folder}");
    notify_pin(&app, &label, &msg);
    set_tray_tooltip(&app, &msg);
    Ok(())
}

async fn pin_ocr_by_label(app: AppHandle, label: String) -> Result<(), String> {
    let (frame, avoid) = pin_frame_and_rect(&app, &label)?;
    let state = app.state::<AppState>();
    let start_ocr_epoch = state.ocr_epoch.load(Ordering::SeqCst);
    let start_clip_epoch = state.clipboard_epoch.load(Ordering::SeqCst);
    let (text, _) = tauri::async_runtime::spawn_blocking(move || recognize_frame_sync(&frame))
        .await
        .map_err(|e| format!("识别任务中断：{e}"))??;
    if state.ocr_epoch.load(Ordering::SeqCst) != start_ocr_epoch {
        return Ok(());
    }
    let alive = state
        .pins
        .lock()
        .map(|pins| pins.contains_key(&label))
        .unwrap_or(false);
    if !alive {
        return Ok(());
    }
    let n = store_and_show_ocr(&app, &state, &text, start_clip_epoch, avoid, true)?;
    let msg = if n == 0 {
        "未识别到文字".to_string()
    } else {
        format!("已识别 {n} 字，已复制")
    };
    notify_pin(&app, &label, &msg);
    set_tray_tooltip(&app, &msg);
    Ok(())
}

#[tauri::command]
pub async fn cmd_pin_ocr(app: AppHandle, window: tauri::WebviewWindow) -> Result<CmdResult<bool>, String> {
    let label = window.label().to_string();
    pin_ocr_by_label(app, label).await?;
    Ok(CmdResult::ok(true))
}

#[tauri::command]
pub async fn cmd_pin_copy(app: AppHandle, window: tauri::WebviewWindow) -> Result<CmdResult<bool>, String> {
    pin_copy_by_label(&app, window.label())?;
    Ok(CmdResult::ok(true))
}

#[tauri::command]
pub async fn cmd_pin_save(app: AppHandle, window: tauri::WebviewWindow) -> Result<CmdResult<bool>, String> {
    pin_save_by_label(app, window.label().to_string()).await?;
    Ok(CmdResult::ok(true))
}

#[tauri::command]
pub fn cmd_pin_close_all(app: AppHandle) -> Result<CmdResult<bool>, String> {
    close_all_pins(&app);
    Ok(CmdResult::ok(true))
}

#[tauri::command]
pub async fn cmd_pin_menu(
    app: AppHandle, window: tauri::WebviewWindow, state: State<'_, AppState>,
) -> Result<CmdResult<bool>, String> {
    use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
    let label = window.label().to_string();
    let (opacity, passthrough, pin_count) = {
        let pins = state.pins.lock().map_err(|e| e.to_string())?;
        let entry = pins.get(&label).ok_or("贴图不存在")?;
        (entry.opacity, entry.passthrough, pins.len())
    };
    let pct = (opacity * 100.0).round() as i32;
    let menu = Menu::new(&app).map_err(|e| format!("构建贴图菜单失败：{e}"))?;
    let ocr = MenuItem::with_id(&app, make_pin_menu_id(&label, "ocr"), "识别文字", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let copy = MenuItem::with_id(&app, make_pin_menu_id(&label, "copy"), "复制图像	Ctrl+C", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let save = MenuItem::with_id(&app, make_pin_menu_id(&label, "save"), "保存图片	Ctrl+S", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let sep1 = PredefinedMenuItem::separator(&app).map_err(|e| e.to_string())?;
    let alpha_menu = Submenu::new(&app, "透明度", true).map_err(|e| e.to_string())?;
    for (p, text, checked) in [
        (100, "100%（不透明）", pct >= 90),
        (80, "80%", (70..90).contains(&pct)),
        (60, "60%", (50..70).contains(&pct)),
        (35, "35%（半透对照）", pct < 50),
    ] {
        let item = CheckMenuItem::with_id(
            &app,
            make_pin_menu_id(&label, &format!("alpha:{p}")),
            text,
            true,
            checked,
            None::<&str>,
        ).map_err(|e| e.to_string())?;
        alpha_menu.append(&item).map_err(|e| e.to_string())?;
    }
    let pass_item = CheckMenuItem::with_id(
        &app,
        make_pin_menu_id(&label, "passthrough"),
        "鼠标穿透（托盘右键可恢复）",
        true,
        passthrough,
        None::<&str>,
    ).map_err(|e| e.to_string())?;
    let sep2 = PredefinedMenuItem::separator(&app).map_err(|e| e.to_string())?;
    let close_one = MenuItem::with_id(&app, make_pin_menu_id(&label, "close"), "关闭此贴图	Esc", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let close_all = MenuItem::with_id(
        &app,
        make_pin_menu_id(&label, "close_all"),
        format!("关闭全部贴图 ({pin_count})"),
        pin_count > 1,
        None::<&str>,
    ).map_err(|e| e.to_string())?;
    for item in [
        &ocr as &dyn tauri::menu::IsMenuItem<_>,
        &copy,
        &save,
        &sep1,
        &alpha_menu,
        &pass_item,
        &sep2,
        &close_one,
        &close_all,
    ] {
        menu.append(item).map_err(|e| e.to_string())?;
    }
    window.popup_menu(&menu).map_err(|e| format!("弹出贴图菜单失败：{e}"))?;
    Ok(CmdResult::ok(true))
}

pub fn handle_pin_menu_event(app: &AppHandle, id: &str) {
    let Some((label, action)) = parse_pin_menu_id(id) else { return };
    let label = label.to_string();
    match action {
        PinMenuAction::Ocr => {
            let app_bg = app.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(e) = pin_ocr_by_label(app_bg.clone(), label.clone()).await {
                    notify_pin(&app_bg, &label, &format!("识别失败：{e}"));
                    set_tray_tooltip(&app_bg, &format!("贴图识别失败：{e}"));
                }
            });
        }
        PinMenuAction::Copy => {
            if let Err(e) = pin_copy_by_label(app, &label) {
                notify_pin(app, &label, &format!("复制失败：{e}"));
                set_tray_tooltip(app, &format!("复制贴图失败：{e}"));
            }
        }
        PinMenuAction::Save => {
            let app_bg = app.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(e) = pin_save_by_label(app_bg.clone(), label.clone()).await {
                    notify_pin(&app_bg, &label, &format!("保存失败：{e}"));
                    set_tray_tooltip(&app_bg, &format!("保存贴图失败：{e}"));
                }
            });
        }
        PinMenuAction::Opacity(pct) => {
            let alpha = clamp_pin_opacity(pct as f64 / 100.0);
            if let Some(state) = app.try_state::<AppState>() {
                if let Ok(mut pins) = state.pins.lock() {
                    if let Some(entry) = pins.get_mut(&label) {
                        entry.opacity = alpha;
                    }
                }
            }
            if let Some(win) = app.get_webview_window(&label) {
                let _ = win.emit("kxy://pin-alpha", alpha);
                let _ = win.emit("kxy://pin-notice", format!("透明度 {pct}%"));
            }
        }
        PinMenuAction::Passthrough => {
            let next = {
                let Some(state) = app.try_state::<AppState>() else { return };
                let Ok(mut pins) = state.pins.lock() else { return };
                let Some(entry) = pins.get_mut(&label) else { return };
                entry.passthrough = !entry.passthrough;
                entry.passthrough
            };
            if let Some(win) = app.get_webview_window(&label) {
                let _ = win.set_ignore_cursor_events(next);
                let msg = if next {
                    "已开启鼠标穿透 · 托盘右键可恢复"
                } else {
                    "已恢复贴图操作"
                };
                let _ = win.emit("kxy://pin-notice", msg);
            }
            sync_tray_pin_menu(app);
            if next {
                set_tray_tooltip(app, "已开启贴图鼠标穿透，可在托盘右键恢复");
            }
        }
        PinMenuAction::Close => {
            if let Some(win) = app.get_webview_window(&label) {
                let _ = win.close();
            }
        }
        PinMenuAction::CloseAll => {
            close_all_pins(app);
        }
    }
}

// ---------------------------------------------------------------- 退出

/// 退出整个程序。UI 按钮 / 托盘 / 热键三条路径都汇到这里。
#[tauri::command]
pub fn cmd_quit(app: AppHandle) -> Result<CmdResult<bool>, String> {
    #[cfg(windows)]
    crate::platform::win_share::cleanup_own_clip();
    app.exit(0);
    Ok(CmdResult::ok(true))
}

/// 托盘提示：空字符串恢复默认；过长时截到 Windows 气泡上限附近。
/// 非空提示约 4 秒后自动恢复，避免一直挂着报警。
static TRAY_NOTICE_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn apply_tray_text(app: &AppHandle, text: &str) {
    use std::sync::Mutex;
    use tauri::tray::TrayIcon;
    let Some(state) = app.try_state::<Mutex<Option<TrayIcon>>>() else { return };
    let Ok(guard) = state.lock() else { return };
    let Some(tray) = guard.as_ref() else { return };
    let msg = if text.is_empty() {
        "KYX — 右键退出".to_string()
    } else {
        let s = format!("KYX — {text}");
        if s.chars().count() > 120 {
            format!("{}…", s.chars().take(119).collect::<String>())
        } else {
            s
        }
    };
    let _ = tray.set_tooltip(Some(msg));
}

pub fn set_tray_tooltip(app: &AppHandle, text: &str) {
    use std::sync::atomic::Ordering;
    if text.is_empty() {
        TRAY_NOTICE_GEN.fetch_add(1, Ordering::SeqCst);
        apply_tray_text(app, "");
        return;
    }
    apply_tray_text(app, text);
    let gen = TRAY_NOTICE_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(4000));
        if TRAY_NOTICE_GEN.load(Ordering::SeqCst) == gen {
            apply_tray_text(&app, "");
        }
    });
}

#[tauri::command]
pub fn cmd_tray_notice(app: AppHandle, text: String) -> Result<CmdResult<bool>, String> {
    set_tray_tooltip(&app, &text);
    Ok(CmdResult::ok(true))
}

// ---------------------------------------------------------------- 测试

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b64_roundtrip() {
        let data: Vec<u8> = (0..=255).collect();
        assert_eq!(b64::dec(&b64::enc(&data)).unwrap(), data);
    }
    #[test]
    fn b64_known_vectors() {
        assert_eq!(b64::enc(b"Man"), "TWFu");
        assert_eq!(b64::enc(b"Ma"), "TWE=");
        assert_eq!(b64::enc(b"M"), "TQ==");
    }
    #[test]
    fn png_roundtrip_pixel_data() {
        let f = Frame::from_rgb(3, 2, vec![
            255, 0, 0, 0, 255, 0, 0, 0, 255,
            10, 20, 30, 40, 50, 60, 70, 80, 90,
        ]).unwrap();
        let png = encode_png_bytes(&f).unwrap();
        let img = image::load_from_memory(&png).unwrap().to_rgb8();
        assert_eq!(img.width(), 3);
        assert_eq!(img.get_pixel(0, 0).0, [255, 0, 0]);
        assert_eq!(img.get_pixel(2, 1).0, [70, 80, 90]);
    }

    #[test]
    fn clamp_ocr_y_never_panics_when_window_approaches_or_exceeds_work_area() {
        // 1920x1080 @ 200% DPI: work_area_h = 984, gap = 16, win_h = 960 (> 984 - 32 = 952)
        assert_eq!(clamp_ocr_y(200, 0, 984, 960, 16), 16);
        // 1366x768 @ 150% DPI: work_area_h = 720, gap = 12, win_h = 720
        assert_eq!(clamp_ocr_y(100, 0, 720, 720, 12), 0);
        // 副屏负坐标且窗口高于工作区
        assert_eq!(clamp_ocr_y(-500, -1080, 600, 700, 8), -1080);
    }
}
