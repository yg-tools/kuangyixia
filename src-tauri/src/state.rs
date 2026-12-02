//! 全局状态：滚动捕获会话与贴图内容在多次 IPC 之间保持。

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::core::stitch::{Frame, StitchConfig, StitchReport};

pub struct PinEntry {
    pub frame: Frame,
    pub opacity: f64,
    pub passthrough: bool,
}

pub struct AppState {
    /// 前端推帧路径的滚动会话
    pub scroll: Mutex<ScrollSession>,
    /// Rust 主导滚动循环的提前停止信号
    pub stop: Arc<AtomicBool>,
    running: Arc<AtomicBool>,
    pub scroll_status: Arc<Mutex<crate::scroll_control::ScrollStatus>>,
    pub scroll_preview: Arc<Mutex<crate::core::scroll_preview::ScrollPreview>>,
    /// 当前贴图内容
    /// 多贴图窗口状态，按窗口 label (`pin-1`, `pin-2`, ...) 索引
    pub pins: Mutex<HashMap<String, PinEntry>>,
    pub pin_sequence: AtomicU64,
    /// 最近一次识别出的文字。结果小窗用它来显示，关掉窗口也不清。
    pub ocr_text: Mutex<Option<String>>,
    pub snapshot: Mutex<Option<crate::core::snapshot::Snapshot>>,
    pub snapshot_sequence: AtomicU64,
    /// 长图复制会加一。识别写剪贴板前对一下，避免慢识别把刚复制的图盖掉。
    pub clipboard_epoch: AtomicU64,
    /// 会话切换、取消或转标注时递增，阻断已过期的后台识别任务弹窗或改剪贴板。
    pub ocr_epoch: AtomicU64,
    pub parked_origin: Mutex<Option<(i32, i32, u32, u32)>>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            scroll: Mutex::new(ScrollSession::default()),
            stop: Arc::new(AtomicBool::new(false)),
            running: Arc::new(AtomicBool::new(false)),
            scroll_status: Arc::new(Mutex::new(crate::scroll_control::ScrollStatus::default())),
            scroll_preview: Arc::new(Mutex::new(crate::core::scroll_preview::ScrollPreview::default())),
            pins: Mutex::new(HashMap::new()),
            pin_sequence: AtomicU64::new(0),
            ocr_text: Mutex::new(None),
            snapshot: Mutex::new(None),
            snapshot_sequence: AtomicU64::new(0),
            clipboard_epoch: AtomicU64::new(0),
            ocr_epoch: AtomicU64::new(0),
            parked_origin: Mutex::new(None),
        }
    }
}

pub struct ScrollRunGuard(Arc<AtomicBool>);
impl Drop for ScrollRunGuard {
    fn drop(&mut self) { self.0.store(false, Ordering::SeqCst); }
}

impl AppState {
    pub fn is_scroll_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    pub fn bump_clipboard_epoch(&self) {
        self.clipboard_epoch.fetch_add(1, Ordering::SeqCst);
    }

    pub fn bump_ocr_epoch(&self) {
        self.ocr_epoch.fetch_add(1, Ordering::SeqCst);
    }

    pub fn begin_scroll(&self) -> Result<ScrollRunGuard, String> {
        self.running.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .map_err(|_| "上一轮滚动尚未结束，请稍后重试".to_string())?;
        self.stop.store(false, Ordering::SeqCst);
        Ok(ScrollRunGuard(self.running.clone()))
    }
}

#[derive(Default)]
pub struct ScrollSession {
    pub active: bool,
    pub roi: Option<(i32, i32, u32, u32)>,
    pub frames: Vec<Frame>,
    pub config: StitchConfig,
    pub last_result: Option<StitchReport>,
}

impl ScrollSession {
    pub fn reset(&mut self) {
        self.active = false;
        self.roi = None;
        self.frames.clear();
        self.last_result = None;
        self.config = StitchConfig::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn concurrent_start_cannot_clear_stop_and_guard_releases() {
        let state = AppState::default();
        let run = state.begin_scroll().unwrap();
        state.stop.store(true, Ordering::SeqCst);
        assert!(state.begin_scroll().is_err());
        assert!(state.stop.load(Ordering::SeqCst));
        drop(run);
        let _next = state.begin_scroll().unwrap();
        assert!(!state.stop.load(Ordering::SeqCst));
    }

    #[test]
    fn clipboard_and_ocr_epochs_increment_independently() {
        let state = AppState::default();
        assert_eq!(state.clipboard_epoch.load(Ordering::SeqCst), 0);
        assert_eq!(state.ocr_epoch.load(Ordering::SeqCst), 0);
        state.bump_ocr_epoch();
        assert_eq!(state.ocr_epoch.load(Ordering::SeqCst), 1);
        assert_eq!(state.clipboard_epoch.load(Ordering::SeqCst), 0);
        state.bump_clipboard_epoch();
        assert_eq!(state.clipboard_epoch.load(Ordering::SeqCst), 1);
    }
}
