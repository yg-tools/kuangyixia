//! 平台适配层 —— OS 相关代码的唯一容身处。
//!
//! 关键决策（ROADMAP R2 修正）：不手写 Win32，改用三个成熟跨平台 crate，
//! 让 Windows / macOS / Linux **共用同一份实现**：
//!   * `xcap`    抓屏与显示器/窗口枚举（Win DXGI/GDI、mac CoreGraphics、Linux X11/Portal）
//!   * `enigo`   鼠标滚轮与光标（SendInput / CGEvent / XTest）
//!   * `arboard` 剪贴板图片（CF_DIB / NSPasteboard / X11）
//!
//! 依赖方向单向：`commands → core / platform`，`core` 不引用本模块。

pub mod desktop;
#[cfg(windows)]
pub mod win_share;
#[cfg(windows)]
pub mod win_ocr;
#[cfg(windows)]
pub mod win_dialog;

use crate::core::stitch::Frame;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    pub fn new(x: i32, y: i32, w: u32, h: u32) -> Self { Self { x, y, w, h } }

    /// 保证落在虚拟桌面范围内（含负坐标显示器），且宽高至少 1px。
    pub fn clamped(self, desktop: Rect) -> Self {
        let dx2 = desktop.x + desktop.w as i32;
        let dy2 = desktop.y + desktop.h as i32;
        let x = self.x.max(desktop.x).min(dx2 - 1);
        let y = self.y.max(desktop.y).min(dy2 - 1);
        let w = self.w.max(1).min((dx2 - x) as u32);
        let h = self.h.max(1).min((dy2 - y) as u32);
        Self { x, y, w, h }
    }

    pub fn center(&self) -> (i32, i32) {
        (self.x + self.w as i32 / 2, self.y + self.h as i32 / 2)
    }
}

#[derive(Debug, Clone)]
pub struct PlatformError(pub String);
impl std::fmt::Display for PlatformError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "平台错误：{}", self.0)
    }
}
impl std::error::Error for PlatformError {}
pub type PResult<T> = Result<T, PlatformError>;

/// 抓屏契约。
pub trait Capture {
    fn desktop_bounds(&self) -> PResult<Rect>;
    fn grab(&self, roi: Rect) -> PResult<Frame>;
    fn cursor_pos(&self) -> PResult<(i32, i32)>;
    /// 光标下窗口的矩形（用于自动识别窗口边界）；无法识别返回 None。
    fn window_rect_at(&self, x: i32, y: i32) -> PResult<Option<Rect>>;
}

/// 滚动契约：位移由 core::stitch 测量，不靠累加滚轮量。
pub trait Scroller {
    fn scroll_down(&self, x: i32, y: i32, clicks: i32) -> PResult<()>;
    /// `amount` 是向下滚动量，60 为半格，30 为四分之一格。
    fn scroll_small(&self, x: i32, y: i32, amount: i32) -> PResult<()> {
        let clicks = (amount.abs() / 120).max(1);
        self.scroll_down(x, y, clicks)
    }
    /// 等画面稳定：连续两帧灰度哈希相同即返回，超时也返回（由调用方再抓一次）。
    fn wait_stable(&self, roi: Rect, capture: &dyn Capture, timeout_ms: u64) -> PResult<()>;
}

/// 剪贴板契约。
pub trait Clipboard {
    fn set_image(&self, f: &Frame) -> PResult<()>;
    fn set_text(&self, s: &str) -> PResult<()>;
}

/// 一帧的轻量指纹（FNV-1a），用于「画面是否稳定」判断。纯 std，平台无关。
pub fn frame_hash(f: &Frame) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in &f.rgb {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// 把前端上报的「窗口内 CSS 逻辑像素」矩形换算成「屏幕绝对物理像素」矩形。
///
/// 为什么必须换算：WebView2 里 `getBoundingClientRect()` 给的是相对窗口的 CSS 像素，
/// 而 xcap 抓屏按屏幕绝对物理像素。在 175% 缩放的高分屏上两者相差 1.75 倍，
/// 不换算就会抓错区域（实测本机：逻辑 2194×1234 / 物理 3840×2160）。
///
/// 三个参数都必须是运行时**实测**值，不许猜常量：
/// * `scale`      来自 `window.scaleFactor()`
/// * `origin`     窗口左上角在屏幕上的物理坐标，来自 `window.innerPosition()`
/// * `desktop`    虚拟桌面物理包围盒，来自平台层
pub fn css_rect_to_physical(r: Rect, scale: f64, origin: (i32, i32), desktop: Rect) -> Rect {
    css_rect_f64_to_physical(r.x as f64, r.y as f64, r.w as f64, r.h as f64, scale, origin, desktop)
}

/// 前端 `logicalRect` 在高 DPI 下调框后会出小数 CSS。先乘 scale 再取整，保留 1 物理像素。
pub fn css_rect_f64_to_physical(
    x: f64, y: f64, w: f64, h: f64, scale: f64, origin: (i32, i32), desktop: Rect,
) -> Rect {
    let s = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    let x = origin.0 + (x * s).round() as i32;
    let y = origin.1 + (y * s).round() as i32;
    let w = (w * s).round().max(1.0) as u32;
    let h = (h * s).round().max(1.0) as u32;
    Rect::new(x, y, w, h).clamped(desktop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_handles_negative_coordinates() {
        let d = Rect::new(-1920, -200, 3840, 1280);
        let c = Rect::new(-3000, 0, 100, 100).clamped(d);
        assert_eq!(c.x, -1920);
        assert!(c.w >= 1);
    }

    #[test]
    fn clamp_zero_size_becomes_one_pixel() {
        let d = Rect::new(0, 0, 1920, 1080);
        let c = Rect::new(10, 10, 0, 0).clamped(d);
        assert_eq!((c.w, c.h), (1, 1));
    }

    #[test]
    fn clamp_respects_right_edge() {
        let d = Rect::new(0, 0, 1920, 1080);
        let c = Rect::new(1900, 1000, 500, 500).clamped(d);
        assert_eq!(c.w, 20);
        assert_eq!(c.h, 80);
    }

    #[test]
    fn frame_hash_changes_with_content() {
        let a = Frame::from_rgb(2, 1, vec![1, 2, 3, 4, 5, 6]).unwrap();
        let b = Frame::from_rgb(2, 1, vec![1, 2, 3, 4, 5, 7]).unwrap();
        assert_ne!(frame_hash(&a), frame_hash(&b));
        assert_eq!(frame_hash(&a), frame_hash(&Frame::from_rgb(2, 1, vec![1, 2, 3, 4, 5, 6]).unwrap()));
    }

    #[test]
    fn css_to_physical_scales_by_factor() {
        let desktop = Rect::new(0, 0, 3840, 2160);
        // 100% 缩放：原样
        assert_eq!(
            css_rect_to_physical(Rect::new(100, 50, 200, 150), 1.0, (0, 0), desktop),
            Rect::new(100, 50, 200, 150)
        );
        // 175% 缩放（本机实测）：CSS 500×300 → 物理 875×525
        assert_eq!(
            css_rect_to_physical(Rect::new(100, 0, 500, 300), 1.75, (0, 0), desktop),
            Rect::new(175, 0, 875, 525)
        );
        // 200%
        assert_eq!(
            css_rect_to_physical(Rect::new(10, 10, 100, 100), 2.0, (0, 0), desktop),
            Rect::new(20, 20, 200, 200)
        );
    }

    #[test]
    fn css_to_physical_adds_window_origin() {
        let desktop = Rect::new(0, 0, 3840, 2160);
        // 窗口不在屏幕原点时，必须把窗口物理偏移加进去
        let r = css_rect_to_physical(Rect::new(0, 0, 100, 100), 1.0, (500, 300), desktop);
        assert_eq!((r.x, r.y), (500, 300));
        // 缩放与偏移同时生效（用正偏移，避免被 clamp 到桌面边界掩盖结果）
        let r = css_rect_to_physical(Rect::new(10, 20, 100, 100), 2.0, (800, 400), desktop);
        assert_eq!((r.x, r.y, r.w, r.h), (820, 440, 200, 200));
    }

    #[test]
    fn fractional_css_keeps_one_physical_pixel() {
        let desktop = Rect::new(0, 0, 3840, 2160);
        let r = css_rect_f64_to_physical(
            57.714285714285715, 45.714285714285715,
            171.42857142857142, 114.28571428571429,
            1.75, (0, 0), desktop,
        );
        assert_eq!((r.x, r.y, r.w, r.h), (101, 80, 300, 200));
    }

    #[test]
    fn css_to_physical_negative_origin_is_clamped_to_desktop() {
        // 桌面含负坐标副屏时，落在桌面内就保留；越界则钳到桌面边界
        let desktop = Rect::new(-1920, 0, 3840, 1080);
        let inside = css_rect_to_physical(Rect::new(100, 0, 100, 100), 1.0, (-1920, 0), desktop);
        assert_eq!(inside.x, -1820);
        // 窗口原点在桌面左边界外 → 钳到桌面 x
        let outside = css_rect_to_physical(Rect::new(0, 0, 100, 100), 1.0, (-3000, 0), desktop);
        assert_eq!(outside.x, -1920);
    }

    #[test]
    fn css_to_physical_rejects_bad_scale() {
        let desktop = Rect::new(0, 0, 1920, 1080);
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            let r = css_rect_to_physical(Rect::new(10, 10, 100, 100), bad, (0, 0), desktop);
            assert_eq!(r, Rect::new(10, 10, 100, 100), "scale={bad} 应退回 1.0");
        }
    }

    #[test]
    fn css_to_physical_clamps_to_desktop() {
        let desktop = Rect::new(0, 0, 1000, 800);
        let r = css_rect_to_physical(Rect::new(900, 700, 500, 500), 1.0, (0, 0), desktop);
        assert_eq!((r.w, r.h), (100, 100));
    }
}
