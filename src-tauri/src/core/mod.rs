//! 平台无关的业务核心。这里的任何模块都不许 `use crate::platform::*`。

pub mod color;
pub mod output;
pub mod pin;
pub mod split;
pub mod stitch;
pub mod snapshot;

pub use stitch::{estimate_delta, stitch_frames, Frame, StitchConfig, StitchReport, StitchError};
pub mod scroll_pace;
pub mod scroll_preview;
