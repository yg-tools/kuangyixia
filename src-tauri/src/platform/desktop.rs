//! 跨平台桌面实现：xcap（抓屏）+ enigo（滚轮）+ arboard（剪贴板）。
//!
//! 同一份代码在 Windows / macOS / Linux 编译运行，无需 cfg 分叉。
//! 这是 ROADMAP R2 把「手写 Win32」改成成熟 crate 后的落点。

use std::borrow::Cow;
use std::time::{Duration, Instant};

use arboard::{Clipboard as ArClipboard, ImageData};
use enigo::{Axis, Coordinate, Enigo, Mouse, Settings};
use xcap::{Monitor, Window};

use super::{frame_hash, Capture, Clipboard, PResult, PlatformError, Rect, Scroller};
use crate::core::stitch::Frame;

fn err<E: std::fmt::Display>(what: &str) -> impl FnOnce(E) -> PlatformError {
    let what = what.to_string();
    move |e| PlatformError(format!("{what}：{e}"))
}

pub struct Desktop {
    enigo: std::sync::Mutex<Option<Enigo>>,
}

impl Desktop {
    pub fn new() -> PResult<Self> {
        // 抓屏和剪贴板无需申请输入模拟权限或连接输入后端。
        Ok(Self { enigo: std::sync::Mutex::new(None) })
    }

    fn with_input<T>(&self, action: impl FnOnce(&mut Enigo) -> PResult<T>) -> PResult<T> {
        let mut input = self.enigo.lock().map_err(|_| PlatformError("输入锁中毒".into()))?;
        if input.is_none() {
            *input = Some(Enigo::new(&Settings::default()).map_err(err("初始化输入模拟"))?);
        }
        action(input.as_mut().expect("输入后端初始化成功"))
    }

    /// 选一个覆盖 (x,y) 的显示器；找不到就退回主显示器 / 第一个。
    fn monitor_at(&self, x: i32, y: i32) -> PResult<Monitor> {
        let all = Monitor::all().map_err(err("枚举显示器"))?;
        for m in &all {
            let mx = m.x().map_err(err("读取显示器 x"))?;
            let my = m.y().map_err(err("读取显示器 y"))?;
            let mw = m.width().map_err(err("读取显示器宽"))? as i32;
            let mh = m.height().map_err(err("读取显示器高"))? as i32;
            if x >= mx && x < mx + mw && y >= my && y < my + mh {
                return Ok(m.clone());
            }
        }
        all.into_iter().next().ok_or_else(|| PlatformError("未找到任何显示器".into()))
    }
}

impl Capture for Desktop {
    fn desktop_bounds(&self) -> PResult<Rect> {
        let all = Monitor::all().map_err(err("枚举显示器"))?;
        if all.is_empty() {
            return Err(PlatformError("未找到任何显示器".into()));
        }
        let mut min_x = i32::MAX;
        let mut min_y = i32::MAX;
        let mut max_x = i32::MIN;
        let mut max_y = i32::MIN;
        for m in &all {
            let x = m.x().map_err(err("读取显示器 x"))?;
            let y = m.y().map_err(err("读取显示器 y"))?;
            let w = m.width().map_err(err("读取显示器宽"))? as i32;
            let h = m.height().map_err(err("读取显示器高"))? as i32;
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x + w);
            max_y = max_y.max(y + h);
        }
        Ok(Rect::new(min_x, min_y, (max_x - min_x) as u32, (max_y - min_y) as u32))
    }

    fn grab(&self, roi: Rect) -> PResult<Frame> {
        let desk = self.desktop_bounds()?;
        let r = roi.clamped(desk);
        let m = self.monitor_at(r.x, r.y)?;

        // capture_region 的坐标是**该显示器局部**坐标
        let mx = m.x().map_err(err("读取显示器 x"))?;
        let my = m.y().map_err(err("读取显示器 y"))?;
        // capture_region 需要 u32 局部坐标；clamp 之后 lx/ly 必为非负
        let lx = (r.x - mx).max(0) as u32;
        let ly = (r.y - my).max(0) as u32;

        let rgba = m
            .capture_region(lx, ly, r.w, r.h)
            .map_err(err("抓屏"))?;
        let (w, h) = (rgba.width() as usize, rgba.height() as usize);

        // xcap 给 RgbaImage（image crate），转成 core 用的 RGB 行主序
        let raw = rgba.into_raw();
        let mut rgb = Vec::with_capacity(w * h * 3);
        for px in raw.chunks_exact(4) {
            rgb.extend_from_slice(&[px[0], px[1], px[2]]);
        }
        Frame::from_rgb(w, h, rgb).map_err(|e| PlatformError(e.to_string()))
    }

    fn cursor_pos(&self) -> PResult<(i32, i32)> {
        self.with_input(|e| e.location().map_err(err("读取光标位置")))
    }

    fn window_rect_at(&self, x: i32, y: i32) -> PResult<Option<Rect>> {
        window_at(x, y, false)
    }

}

impl Desktop {
    /// 鼠标预选应识别透明捕获层下面的外部窗口。
    pub fn window_behind_overlay(&self, x: i32, y: i32) -> PResult<Option<Rect>> {
        window_at(x, y, true)
    }

    /// 带取消检查的画面稳定等待，避免按 Esc 后继续阻塞整段 settle 周期。
    pub fn wait_stable_until(
        &self,
        roi: Rect,
        capture: &dyn Capture,
        timeout_ms: u64,
        cancel: Option<&std::sync::atomic::AtomicBool>,
    ) -> PResult<()> {
        let is_cancelled = || cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::SeqCst));
        if is_cancelled() {
            return Ok(());
        }
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        let first = capture.grab(roi).map_err(|e| PlatformError(e.to_string()))?;
        let mut prev_hash = frame_hash(&first);
        let mut stable_count = 0u32;

        while Instant::now() < deadline {
            if is_cancelled() {
                return Ok(());
            }
            for _ in 0..2 {
                std::thread::sleep(Duration::from_millis(20));
                if is_cancelled() {
                    return Ok(());
                }
            }
            let cur = capture.grab(roi).map_err(|e| PlatformError(e.to_string()))?;
            let h = frame_hash(&cur);
            if h == prev_hash {
                stable_count += 1;
                if stable_count >= 2 {
                    return Ok(());
                }
            } else {
                stable_count = 0;
            }
            prev_hash = h;
        }
        Ok(())
    }

    /// 在当前光标处滚轮，不移动鼠标。自动长截图用这个，避免把光标拉回选区中间。
    pub fn scroll_wheel_at_cursor(&self, amount: i32) -> PResult<()> {
        #[cfg(windows)]
        {
            #[link(name = "user32")]
            extern "system" { fn mouse_event(flags: u32, dx: u32, dy: u32, data: u32, extra: usize); }
            let delta = -amount.abs();
            unsafe { mouse_event(0x0800, 0, 0, delta as u32, 0); }
            Ok(())
        }
        #[cfg(not(windows))]
        {
            let clicks = (amount.abs() / 120).max(1);
            self.with_input(|e| e.scroll(clicks, Axis::Vertical).map_err(err("发送滚轮")))
        }
    }
}

fn window_at(x: i32, y: i32, skip_self: bool) -> PResult<Option<Rect>> {
    let wins = Window::all().map_err(err("枚举窗口"))?;
    for window in wins {
        if window.is_minimized().unwrap_or(true) { continue; }
        if skip_self && window.pid().ok() == Some(std::process::id()) { continue; }
        let (Ok(wx), Ok(wy), Ok(ww), Ok(wh)) =
            (window.x(), window.y(), window.width(), window.height()) else { continue };
        if x >= wx && x < wx + ww as i32 && y >= wy && y < wy + wh as i32 {
            return Ok(Some(Rect::new(wx, wy, ww, wh)));
        }
    }
    Ok(None)
}

impl Scroller for Desktop {
    fn scroll_small(&self, x: i32, y: i32, amount: i32) -> PResult<()> {
        #[cfg(windows)]
        {
            #[link(name = "user32")]
            extern "system" { fn mouse_event(flags: u32, dx: u32, dy: u32, data: u32, extra: usize); }
            let delta = -amount.abs();
            self.with_input(|e| {
                e.move_mouse(x, y, Coordinate::Abs).map_err(err("移动光标"))?;
                // 滚动量由档位决定：快档半格，慢档四分之一格。
                unsafe { mouse_event(0x0800, 0, 0, delta as u32, 0); }
                Ok(())
            })
        }
        #[cfg(not(windows))]
        {
            let clicks = (amount.abs() / 120).max(1);
            self.scroll_down(x, y, clicks)
        }
    }

    fn scroll_down(&self, x: i32, y: i32, clicks: i32) -> PResult<()> {
        self.with_input(|e| {
            e.move_mouse(x, y, Coordinate::Abs).map_err(err("移动光标"))?;
            e.scroll(clicks.abs(), Axis::Vertical).map_err(err("发送滚轮"))
        })
    }

    fn wait_stable(&self, roi: Rect, capture: &dyn Capture, timeout_ms: u64) -> PResult<()> {
        self.wait_stable_until(roi, capture, timeout_ms, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constructing_capture_backend_does_not_initialize_input() {
        let desktop = Desktop::new().unwrap();
        assert!(desktop.enigo.lock().unwrap().is_none());
    }
}

impl Clipboard for Desktop {
    fn set_image(&self, f: &Frame) -> PResult<()> {
        #[cfg(windows)]
        {
            match super::win_share::set_images(std::slice::from_ref(f)) {
                Ok(()) => return Ok(()),
                Err(e) => eprintln!("增强剪贴板失败，回退到位图：{e}"),
            }
        }
        let mut rgba = Vec::with_capacity(f.w * f.h * 4);
        for px in f.rgb.chunks_exact(3) {
            rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
        }
        let img = ImageData {
            width: f.w,
            height: f.h,
            bytes: Cow::Owned(rgba),
        };
        let mut cb = ArClipboard::new().map_err(err("打开剪贴板"))?;
        cb.set_image(img).map_err(err("写入剪贴板图片"))
    }

    fn set_text(&self, s: &str) -> PResult<()> {
        let mut cb = ArClipboard::new().map_err(err("打开剪贴板"))?;
        cb.set_text(s.to_string()).map_err(err("写入剪贴板文字"))
    }
}
