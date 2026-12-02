//! 滚动长截图拼接核心 —— 平台 / UI 无关，纯 std，可单独 `cargo test`。
//!
//! Python 参考实现见 `algo/stitcher.py`。
//! 两个实现共用同一套常量与语义，移植时逐函数对照即可。

use std::fmt;

// ---------------------------------------------------------------- 数据结构

/// 一帧图像：行主序 RGB，长度 = w*h*3。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<u8>,
}

impl Frame {
    pub fn new(w: usize, h: usize) -> Self {
        Self { w, h, rgb: vec![0u8; w * h * 3] }
    }

    pub fn from_rgb(w: usize, h: usize, rgb: Vec<u8>) -> Result<Self, StitchError> {
        let need = w.checked_mul(h).and_then(|n| n.checked_mul(3))
            .filter(|_| w > 0 && h > 0)
            .ok_or_else(|| StitchError::BadSize("宽高为零或尺寸溢出".into()))?;
        if rgb.len() != need {
            return Err(StitchError::BadSize(format!(
                "rgb 长度 {} != w*h*3 = {}", rgb.len(), need
            )));
        }
        Ok(Self { w, h, rgb })
    }

    /// 取 `[row_start, row_end)` 行，组成新 Frame。越界自动收敛。
    pub fn rows(&self, row_start: usize, row_end: usize) -> Frame {
        let a = row_start.min(self.h);
        let b = row_end.min(self.h);
        let n = b.saturating_sub(a);
        let mut out = Vec::with_capacity(n * self.w * 3);
        if n > 0 {
            out.extend_from_slice(&self.rgb[a * self.w * 3..b * self.w * 3]);
        }
        Frame { w: self.w, h: n, rgb: out }
    }
}

#[derive(Debug, Clone)]
pub enum StitchError {
    BadSize(String),
    NoFrames,
    TooShort { h: usize, need: usize },
}

impl fmt::Display for StitchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadSize(s) => write!(f, "帧尺寸不一致：{s}"),
            Self::NoFrames => write!(f, "没有帧可拼"),
            Self::TooShort { h, need } => write!(f, "ROI 太矮（{h}px），需要 > {need}px"),
        }
    }
}
impl std::error::Error for StitchError {}

#[derive(Debug, Clone)]
pub struct StitchConfig {
    pub band: usize,
    pub margin: usize,
    /// 列降采样步长。垂直方向**必须逐行**：v1 实测 4px 粗搜在逐像素纹理上会漏解。
    pub col_step: usize,
    pub min_delta: usize,
    pub bottom_frames: usize,
    pub max_height: usize,
    pub max_frames: usize,
    /// 残差阈值。真实滚动残差≈0；整帧变化（动画/切页）约 50。
    pub max_residual: f64,
    pub anchor_fractions: [f64; 3],
}

impl Default for StitchConfig {
    fn default() -> Self {
        Self {
            band: 64,
            margin: 16,
            col_step: 2,
            min_delta: 2,
            bottom_frames: 2,
            max_height: 16_000,
            max_frames: 200,
            max_residual: 20.0,
            anchor_fractions: [0.06, 0.36, 0.66],
        }
    }
}

impl StitchConfig {
    pub fn validate(&self) -> Result<(), StitchError> {
        if self.band == 0 || self.col_step == 0 || self.bottom_frames == 0
            || self.max_height == 0 || self.max_frames == 0
            || self.margin.checked_add(self.band).is_none()
            || !self.max_residual.is_finite() || self.max_residual < 0.0
            || self.anchor_fractions.iter().any(|x| !x.is_finite() || !(0.0..=1.0).contains(x)) {
            return Err(StitchError::BadSize("拼接参数无效".into()));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct StitchReport {
    pub deltas: Vec<usize>,
    pub residuals: Vec<f64>,
    pub skipped: Vec<usize>,
    pub stop_reason: &'static str,
    pub height: usize,
}

// ---------------------------------------------------------------- 算法

/// RGB → 灰度（系数与 Python 版完全一致）。
pub fn to_gray(f: &Frame) -> Vec<u8> {
    let mut out = Vec::with_capacity(f.w * f.h);
    for px in f.rgb.chunks_exact(3) {
        let v = 0.299 * px[0] as f32 + 0.587 * px[1] as f32 + 0.114 * px[2] as f32;
        out.push(v.clamp(0.0, 255.0) as u8);
    }
    out
}

fn anchor_windows(w: usize, cfg: &StitchConfig) -> Vec<(usize, usize)> {
    let bw = (w / 4).max(8).min(w);
    cfg.anchor_fractions
        .iter()
        .map(|&fr| {
            let x0 = ((w as f64 * fr) as usize).min(w - bw);
            (x0, bw)
        })
        .collect()
}

#[inline]
fn band_cols(bw: usize, step: usize) -> usize {
    bw.div_ceil(step)
}

fn match_anchors_info(
    pg: &[u8], cg: &[u8], w: usize, ar: usize, cfg: &StitchConfig,
) -> (usize, f64, Vec<(usize, f64)>, usize) {
    let limit = ar;
    let step = cfg.col_step.max(1);
    let mut per_band = Vec::with_capacity(3);
    let mut informative = Vec::with_capacity(3);

    for (x0, bw) in anchor_windows(w, cfg) {
        let cols = band_cols(bw, step);
        let mut anchor = Vec::with_capacity(cfg.band * cols);
        for r in 0..cfg.band {
            let row = (ar + r) * w;
            for c in 0..cols {
                anchor.push(pg[row + x0 + c * step] as i32);
            }
        }

        let v_tex = if cfg.band > 1 && cols > 0 {
            let mut v_sum: i64 = 0;
            for r in 0..(cfg.band - 1) {
                for c in 0..cols {
                    v_sum += (anchor[(r + 1) * cols + c] - anchor[r * cols + c]).abs() as i64;
                }
            }
            v_sum as f64 / ((cfg.band - 1) * cols) as f64
        } else {
            0.0
        };

        let sad_at = |y: usize| -> f64 {
            let mut sum: i64 = 0;
            for r in 0..cfg.band {
                let row = (y + r) * w;
                for c in 0..cols {
                    let v = cg[row + x0 + c * step] as i32;
                    sum += (anchor[r * cols + c] - v).abs() as i64;
                }
            }
            sum as f64 / (cfg.band * cols) as f64
        };

        let mut best_y = 0usize;
        let mut best = f64::INFINITY;
        for y in (0..=limit).rev() {
            let s = sad_at(y);
            if s < best {
                best = s;
                best_y = y;
            }
            if best == 0.0 { break; }
        }
        let item = (limit - best_y, best);
        per_band.push(item);
        if v_tex >= 0.8 {
            informative.push(item);
        }
    }

    let pool = if informative.is_empty() { &per_band } else { &informative };
    let chosen = if pool.len() == 2 {
        let (mut a, mut b) = (pool[0], pool[1]);
        if a.0 > b.0 { std::mem::swap(&mut a, &mut b); }
        if a.0 <= cfg.min_delta && b.0 > cfg.min_delta && b.1 <= cfg.max_residual.min(5.0) {
            b.0
        } else if b.1 < a.1 {
            b.0
        } else {
            a.0
        }
    } else {
        let mut ds: Vec<usize> = pool.iter().map(|p| p.0).collect();
        ds.sort_unstable();
        ds[ds.len() / 2]
    };

    let mut matched: Vec<f64> = pool.iter().filter(|p| p.0 == chosen).map(|p| p.1).collect();
    let residual = if matched.is_empty() {
        pool.iter().map(|p| p.1).fold(f64::INFINITY, f64::min)
    } else {
        matched.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        matched[matched.len() / 2]
    };

    (chosen, residual, per_band, informative.len())
}

fn mid_region_diff(pg: &[u8], cg: &[u8], w: usize, h: usize) -> f64 {
    let (y0, y1) = (h / 6, h * 2 / 3);
    if y1 <= y0 {
        return 0.0;
    }
    let mut diff_sum: u64 = 0;
    let mut diff_cnt: u64 = 0;
    let mut y = y0;
    while y < y1 {
        let mut x = 0usize;
        while x < w {
            let idx = y * w + x;
            diff_sum += pg[idx].abs_diff(cg[idx]) as u64;
            diff_cnt += 1;
            x += 4;
        }
        y += 4;
    }
    if diff_cnt > 0 { diff_sum as f64 / diff_cnt as f64 } else { 0.0 }
}

fn scan_stationary_bottom(pg: &[u8], cg: &[u8], w: usize, h: usize) -> usize {
    let mut content_bottom = h;
    let col_stride = 2usize.min(w.max(1));
    for ry in ((h / 2 + 1)..h).rev() {
        let mut r_sum: u64 = 0;
        let mut r_cnt: u64 = 0;
        let mut x = 0usize;
        while x < w {
            let idx = ry * w + x;
            r_sum += pg[idx].abs_diff(cg[idx]) as u64;
            r_cnt += 1;
            x += col_stride;
        }
        let row_diff = if r_cnt > 0 { r_sum as f64 / r_cnt as f64 } else { 0.0 };
        if row_diff <= 2.0 {
            content_bottom = ry;
        } else {
            break;
        }
    }
    content_bottom
}

fn stationary_band_has_structure(gray: &[u8], w: usize, h: usize, content_bottom: usize) -> bool {
    let top = content_bottom.saturating_sub(1);
    if top >= h || w == 0 {
        return false;
    }
    let col_stride = 2usize.min(w.max(1));
    let mut lo = 255u8;
    let mut hi = 0u8;
    for ry in top..h {
        let mut x = 0usize;
        while x < w {
            let v = gray[ry * w + x];
            if v < lo { lo = v; }
            if v > hi { hi = v; }
            x += col_stride;
        }
    }
    hi.saturating_sub(lo) >= 12
}

fn reverse_match_above(
    curr_gray: &[u8], ref_gray: &[u8], w: usize, h: usize, cfg: &StitchConfig,
) -> Option<(usize, f64)> {
    let ar = h.checked_sub(cfg.margin + cfg.band)?;
    let (d, r, _, info_cnt) = match_anchors_info(curr_gray, ref_gray, w, ar, cfg);
    if d > cfg.min_delta && r <= cfg.max_residual && info_cnt > 0 {
        return Some((d, r));
    }
    if h >= cfg.band * 2 + 48 && mid_region_diff(curr_gray, ref_gray, w, h) > 2.5 {
        let content_bottom = scan_stationary_bottom(curr_gray, ref_gray, w, h);
        let footer_h = h - content_bottom;
        let margin_above = cfg.margin.min(8);
        if footer_h > cfg.margin
            && footer_h <= h * 2 / 5
            && content_bottom > cfg.band + margin_above + 16
        {
            let ar_above = content_bottom - margin_above - cfg.band;
            let (d2, r2, _, info_cnt2) = match_anchors_info(curr_gray, ref_gray, w, ar_above, cfg);
            if d2 > cfg.min_delta && r2 <= cfg.max_residual && info_cnt2 > 0 {
                return Some((d2, r2));
            }
        }
    }
    None
}

fn estimate_motion_gray_with_prev(
    pg: &[u8], cg: &[u8], w: usize, h: usize, cfg: &StitchConfig, prev_footer_h: usize,
) -> Result<(usize, f64, Vec<(usize, f64)>, usize), StitchError> {
    cfg.validate()?;
    let pixels = w.checked_mul(h).filter(|_| w > 0 && h > 0)
        .ok_or_else(|| StitchError::BadSize("宽高为零或尺寸溢出".into()))?;
    let need = cfg.margin + cfg.band;
    if h <= need {
        return Err(StitchError::TooShort { h, need });
    }
    if pg.len() != pixels || cg.len() != pixels {
        return Err(StitchError::BadSize("灰度缓冲长度不足".into()));
    }

    let ar = h - cfg.margin - cfg.band;
    let (delta, residual, per_band, _) = match_anchors_info(pg, cg, w, ar, cfg);
    if h < cfg.band * 2 + 48 {
        return Ok((delta, residual, per_band, 0));
    }

    if delta > cfg.min_delta {
        let content_bottom = scan_stationary_bottom(pg, cg, w, h);
        let cand_fh = h - content_bottom;
        let margin_above = cfg.margin.min(8);
        if cand_fh > cfg.margin
            && cand_fh <= cfg.margin + cfg.band
            && content_bottom > cfg.band + margin_above + 16
            && stationary_band_has_structure(pg, w, h, content_bottom)
            && mid_region_diff(pg, cg, w, h) > 2.5
        {
            let ar_above = content_bottom - margin_above - cfg.band;
            let (d2, r2, pb2, info2) = match_anchors_info(pg, cg, w, ar_above, cfg);
            if info2 > 0
                && r2 <= cfg.max_residual
                && d2 > cfg.min_delta
                && (residual > cfg.max_residual || r2 + 0.5 < residual)
            {
                return Ok((d2, r2, pb2, cand_fh));
            }
        }
        if residual > cfg.max_residual && prev_footer_h > cfg.margin {
            let cb_prev = h.saturating_sub(prev_footer_h);
            if cb_prev > cfg.band + margin_above + 16 {
                let ar_prev = cb_prev - margin_above - cfg.band;
                let (dp, rp, pbp, infop) = match_anchors_info(pg, cg, w, ar_prev, cfg);
                if infop > 0 && rp <= cfg.max_residual && dp > cfg.min_delta {
                    return Ok((dp, rp, pbp, 0));
                }
            }
        }
        return Ok((delta, residual, per_band, 0));
    }

    // 底部看似未动时，快速抽样检查中段画面是否仍在滚动（识别固定底栏）
    if mid_region_diff(pg, cg, w, h) > 2.5 {
        let content_bottom = scan_stationary_bottom(pg, cg, w, h);
        let footer_h = h - content_bottom;
        let margin_above = cfg.margin.min(8);
        if footer_h > cfg.margin
            && footer_h <= h * 2 / 5
            && content_bottom > cfg.band + margin_above + 16
        {
            let ar_above = content_bottom - margin_above - cfg.band;
            let (d2, r2, pb2, _) = match_anchors_info(pg, cg, w, ar_above, cfg);
            if r2 <= cfg.max_residual && d2 > cfg.min_delta {
                return Ok((d2, r2, pb2, footer_h));
            }
            if r2 > cfg.max_residual && stationary_band_has_structure(pg, w, h, content_bottom) {
                return Ok((d2, r2, pb2, 0));
            }
        }
        if prev_footer_h > cfg.margin {
            let margin_above = cfg.margin.min(8);
            let cb_prev = h.saturating_sub(prev_footer_h);
            if cb_prev > cfg.band + margin_above + 16 {
                let ar_prev = cb_prev - margin_above - cfg.band;
                let (dp, rp, pbp, infop) = match_anchors_info(pg, cg, w, ar_prev, cfg);
                if infop > 0 && rp <= cfg.max_residual && dp > cfg.min_delta {
                    return Ok((dp, rp, pbp, 0));
                }
            }
        }
    }

    Ok((delta, residual, per_band, 0))
}

fn estimate_motion_gray(
    pg: &[u8], cg: &[u8], w: usize, h: usize, cfg: &StitchConfig,
) -> Result<(usize, f64, Vec<(usize, f64)>, usize), StitchError> {
    estimate_motion_gray_with_prev(pg, cg, w, h, cfg, 0)
}

/// 在灰度图上测位移。返回 `(中位位移, 残差, 各锚带 (位移, 残差))`。
pub fn estimate_delta_gray(
    pg: &[u8], cg: &[u8], w: usize, h: usize, cfg: &StitchConfig,
) -> Result<(usize, f64, Vec<(usize, f64)>), StitchError> {
    let (delta, residual, per_band, _) = estimate_motion_gray(pg, cg, w, h, cfg)?;
    Ok((delta, residual, per_band))
}

/// 便捷包装：直接传两帧。
pub fn estimate_delta(
    prev: &Frame, curr: &Frame, cfg: &StitchConfig,
) -> Result<(usize, f64, Vec<(usize, f64)>), StitchError> {
    if prev.w != curr.w || prev.h != curr.h {
        return Err(StitchError::BadSize("两帧宽高不同".into()));
    }
    estimate_delta_gray(&to_gray(prev), &to_gray(curr), prev.w, prev.h, cfg)
}

/// 把连续帧拼成一张长图。
///
/// 约定：`frames[i]` 与 `frames[i-1]` 有重叠（`delta < 帧高 - margin - band`）。
/// 异常帧被丢弃时保持参考帧不变，下一帧测的是「累计位移」，跳过不破坏拼接。
pub fn stitch_frames(
    frames: &[Frame], cfg: &StitchConfig,
) -> Result<(Frame, StitchReport), StitchError> {
    let first = frames.first().ok_or(StitchError::NoFrames)?;
    let mut stitcher = Stitcher::new(first, cfg.clone())?;
    for frame in frames.iter().skip(1) {
        if stitcher.is_done() { break; }
        stitcher.push(frame)?;
    }
    Ok(stitcher.finish())
}

/// 增量拼接：只保留输出图与最近接受帧的灰度，不缓存整段截图，也不二次算位移。
pub struct Stitcher {
    cfg: StitchConfig,
    w: usize,
    h: usize,
    reference: Vec<u8>,
    rgb: Vec<u8>,
    seen: usize,
    bottom: usize,
    report: StitchReport,
    undo: Vec<StitchCheckpoint>,
    aligning: bool,
    active_footer_h: usize,
    last_footer_h: usize,
}

struct StitchCheckpoint {
    reference: Vec<u8>,
    seen: usize,
    report: StitchReport,
    overwritten_tail: Vec<u8>,
    active_footer_h: usize,
}

impl Stitcher {
    pub fn new(first: &Frame, cfg: StitchConfig) -> Result<Self, StitchError> {
        cfg.validate()?;
        Self::validate_frame(first)?;
        let height = first.h.min(cfg.max_height);
        let reason = if height >= cfg.max_height { "max_height" }
            else if cfg.max_frames == 1 { "max_frames" } else { "exhausted" };
        Ok(Self {
            w: first.w, h: first.h, reference: to_gray(first),
            rgb: first.rgb[..height * first.w * 3].to_vec(),
            cfg, seen: 1, bottom: 0,
            report: StitchReport { height, stop_reason: reason, ..Default::default() },
            undo: Vec::new(), aligning: false, active_footer_h: 0, last_footer_h: 0,
        })
    }

    fn validate_frame(frame: &Frame) -> Result<(), StitchError> {
        let expected = frame.w.checked_mul(frame.h).and_then(|n| n.checked_mul(3));
        if frame.w == 0 || frame.h == 0 || expected != Some(frame.rgb.len()) {
            return Err(StitchError::BadSize("帧尺寸或 RGB 缓冲无效".into()));
        }
        Ok(())
    }

    pub fn is_done(&self) -> bool { self.report.stop_reason != "exhausted" }
    pub fn height(&self) -> usize { self.report.height }
    pub fn frames(&self) -> usize { self.seen }
    pub fn accepted_frames(&self) -> usize { self.report.deltas.len() + 1 }
    pub fn can_undo(&self) -> bool { !self.undo.is_empty() }
    pub fn needs_alignment(&self) -> bool { self.aligning }
    pub fn last_footer_height(&self) -> usize { self.last_footer_h }

    /// 撤回只改变本次截图内存；先回到保留画面的末尾才能继续追加。
    pub fn undo_last(&mut self) -> bool {
        let Some(checkpoint) = self.undo.pop() else { return false };
        self.reference = checkpoint.reference;
        self.seen = checkpoint.seen;
        self.report = checkpoint.report;
        let target_bytes = self.report.height * self.w * 3;
        self.rgb.truncate(target_bytes);
        if !checkpoint.overwritten_tail.is_empty() && checkpoint.overwritten_tail.len() <= target_bytes {
            let tail_start = target_bytes - checkpoint.overwritten_tail.len();
            self.rgb[tail_start..target_bytes].copy_from_slice(&checkpoint.overwritten_tail);
        }
        self.bottom = 0;
        self.aligning = true;
        self.active_footer_h = checkpoint.active_footer_h;
        self.last_footer_h = 0;
        true
    }

    /// 固定比例的预览行，追加时只采样新增部分，不复制整张原图。
    pub fn preview_rows(&self, start: usize, max_width: usize) -> Frame {
        let width = self.w.min(max_width.max(1));
        let height = (self.height() * width / self.w).max(1);
        let start = start.min(height);
        let mut image = Frame::new(width, height - start);
        for y in start..height {
            let source_y = (y * self.w / width).min(self.height() - 1);
            for x in 0..width {
                let source_x = x * self.w / width;
                let source = (source_y * self.w + source_x) * 3;
                let target = ((y - start) * width + x) * 3;
                image.rgb[target..target + 3].copy_from_slice(&self.rgb[source..source + 3]);
            }
        }
        image
    }

    pub fn width(&self) -> usize { self.w }
    pub fn image(&self) -> Frame {
        Frame { w: self.w, h: self.height(), rgb: self.rgb.clone() }
    }

    pub fn push(&mut self, frame: &Frame) -> Result<(usize, f64), StitchError> {
        self.push_with_bottom_detection(frame, true)
    }

    /// 手动滚动允许停顿、悬停和回滚；只有可拼接的新内容计入帧数上限。
    pub fn push_manual(&mut self, frame: &Frame) -> Result<(usize, f64), StitchError> {
        self.push_with_bottom_detection(frame, false)
    }

    fn push_with_bottom_detection(&mut self, frame: &Frame, detect_bottom: bool) -> Result<(usize, f64), StitchError> {
        Self::validate_frame(frame)?;
        if frame.w != self.w || frame.h != self.h {
            return Err(StitchError::BadSize("两帧宽高不同".into()));
        }
        if self.is_done() { return Ok((0, 0.0)); }
        self.last_footer_h = 0;
        let gray = to_gray(frame);
        let (delta, residual, _, footer_h) = estimate_motion_gray_with_prev(
            &self.reference, &gray, self.w, self.h, &self.cfg, self.active_footer_h,
        )?;
        if self.aligning {
            if (residual <= self.cfg.max_residual && delta <= 16)
                || reverse_match_above(&gray, &self.reference, self.w, self.h, &self.cfg).is_some()
            {
                self.aligning = false;
            }
            return Ok((delta, residual));
        }
        if !detect_bottom {
            if residual > self.cfg.max_residual || delta <= self.cfg.min_delta {
                self.bottom = 0;
                return Ok((delta, residual));
            }
            // 用户向上回滚到接缝上方尚未重新滚过接缝时，跳过本帧，不重复追加已有画面。
            if let Some((_rev_delta, rev_res)) =
                reverse_match_above(&gray, &self.reference, self.w, self.h, &self.cfg)
            {
                if rev_res + 1.0 < residual {
                    self.bottom = 0;
                    return Ok((0, rev_res));
                }
            }
        }
        let index = self.seen;
        self.seen += 1;
        if residual > self.cfg.max_residual {
            self.report.skipped.push(index);
            self.bottom = 0;
        } else if delta <= self.cfg.min_delta {
            self.bottom += 1;
            if self.bottom >= self.cfg.bottom_frames { self.report.stop_reason = "bottom"; }
        } else {
            // 灰度检查点合计约 24 MiB，最多保留 8 次；原图只保留一份。
            let limit = (24 * 1024 * 1024 / self.reference.len().max(1)).clamp(1, 8);
            if self.undo.len() >= limit { self.undo.remove(0); }
            let take = delta.min(self.cfg.max_height - self.report.height);
            let prev_active_fh = self.active_footer_h;
            let stride = self.w * 3;
            let overwritten_tail = if footer_h > 0 && self.report.height >= footer_h {
                let tail_bytes = footer_h * stride;
                let keep_end = self.report.height * stride;
                let saved_tail = self.rgb[keep_end - tail_bytes..keep_end].to_vec();
                self.rgb.truncate(keep_end - tail_bytes);
                let content_bottom = self.h - footer_h;
                let body_start = (content_bottom - delta) * stride;
                let body_end = body_start + take * stride;
                let footer_start = content_bottom * stride;
                let footer_end = self.h * stride;
                self.rgb.extend_from_slice(&frame.rgb[body_start..body_end]);
                self.rgb.extend_from_slice(&frame.rgb[footer_start..footer_end]);
                self.active_footer_h = footer_h;
                self.last_footer_h = footer_h;
                saved_tail
            } else if prev_active_fh > 0
                && self.report.height >= prev_active_fh
                && delta + prev_active_fh <= self.h
            {
                let tail_bytes = prev_active_fh * stride;
                let keep_end = self.report.height * stride;
                let saved_tail = self.rgb[keep_end - tail_bytes..keep_end].to_vec();
                self.rgb.truncate(keep_end - tail_bytes);
                let start = (self.h - prev_active_fh - delta) * stride;
                let end = start + (prev_active_fh + take) * stride;
                self.rgb.extend_from_slice(&frame.rgb[start..end]);
                self.active_footer_h = 0;
                self.last_footer_h = prev_active_fh;
                saved_tail
            } else {
                // 截断时保留新增区的开头，保证与前一帧连续，不能取末尾 take 行。
                let start = (self.h - delta) * stride;
                self.rgb.extend_from_slice(&frame.rgb[start..start + take * stride]);
                self.active_footer_h = 0;
                self.last_footer_h = 0;
                Vec::new()
            };
            self.undo.push(StitchCheckpoint {
                reference: self.reference.clone(),
                seen: index,
                report: self.report.clone(),
                overwritten_tail,
                active_footer_h: prev_active_fh,
            });
            self.report.height += take;
            self.report.deltas.push(take);
            self.report.residuals.push(residual);
            self.reference = gray;
            self.bottom = 0;
            if self.report.height >= self.cfg.max_height { self.report.stop_reason = "max_height"; }
        }
        if !self.is_done() && self.seen >= self.cfg.max_frames {
            self.report.stop_reason = "max_frames";
        }
        Ok((delta, residual))
    }

    pub fn finish(self) -> (Frame, StitchReport) {
        (Frame { w: self.w, h: self.report.height, rgb: self.rgb }, self.report)
    }
}

// ---------------------------------------------------------------- 测试

#[cfg(test)]
mod tests {
    use super::*;

    fn lcg(state: &mut u64) -> u8 {
        *state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (*state >> 33) as u8
    }

    fn make_page(w: usize, h: usize, seed: u64) -> Vec<u8> {
        let mut s = seed;
        (0..w * h * 3).map(|_| lcg(&mut s)).collect()
    }

    fn frame_from(page: &[u8], w: usize, h: usize, off: usize) -> Frame {
        Frame::from_rgb(w, h, page[off * w * 3..(off + h) * w * 3].to_vec()).unwrap()
    }

    fn paint_rect(f: &mut Frame, rows: std::ops::Range<usize>,
                  cols: std::ops::Range<usize>, c: [u8; 3]) {
        for y in rows {
            for x in cols.clone() {
                let i = (y * f.w + x) * 3;
                f.rgb[i..i + 3].copy_from_slice(&c);
            }
        }
    }

    #[test]
    fn estimate_delta_is_exact_on_random_textures() {
        let (w, h) = (320, 300);
        let page = make_page(w, 1400, 7);
        let (a, b) = (frame_from(&page, w, h, 0), frame_from(&page, w, h, 37));
        let (d, r, _) = estimate_delta(&a, &b, &StitchConfig::default()).unwrap();
        assert_eq!(d, 37);
        assert!(r < 1.0, "残差应接近 0，实得 {r}");
    }

    #[test]
    fn stitch_restores_original_page_pixel_for_pixel() {
        let (w, h) = (320, 300);
        let page = make_page(w, 1400, 11);
        let offsets = [0usize, 43, 101, 160, 228, 300, 372, 444, 516, 588, 660];
        let frames: Vec<Frame> = offsets.iter().map(|&o| frame_from(&page, w, h, o)).collect();
        let (out, rep) = stitch_frames(&frames, &StitchConfig::default()).unwrap();
        let expected_h = *offsets.last().unwrap() + h;

        assert_eq!(out.h, expected_h);
        assert_eq!(out.rgb, page[..expected_h * w * 3], "必须逐字节还原原页面");
        assert_eq!(rep.stop_reason, "exhausted");
        assert_eq!(rep.deltas.iter().sum::<usize>(), *offsets.last().unwrap());
        assert!(rep.skipped.is_empty(), "不该有误杀：{:?}", rep.skipped);
    }

    #[test]
    fn sticky_footer_and_narrow_column_stitch_without_false_bottom_or_repeated_bars() {
        let (w, h) = (800, 800);
        let page = make_page(w, 2300, 991);

        // 场景 A：底部 80px 全宽固定底栏，穿透测准位移且中间不夹杂重复底栏
        let mut footer_frames = Vec::new();
        for off in [0usize, 350, 700] {
            let mut f = frame_from(&page, w, h, off);
            paint_rect(&mut f, 720..800, 0..800, [240, 240, 240]);
            footer_frames.push(f);
        }
        let (out_f, rep_f) = stitch_frames(&footer_frames, &StitchConfig::default()).unwrap();
        assert_eq!(rep_f.stop_reason, "exhausted");
        assert_eq!(rep_f.deltas, vec![350, 350]);
        assert_eq!(out_f.h, 1500);
        assert_eq!(&out_f.rgb[..1420 * w * 3], &page[..1420 * w * 3]);
        assert_eq!(
            &out_f.rgb[1420 * w * 3..1500 * w * 3],
            &footer_frames[2].rgb[720 * w * 3..800 * w * 3]
        );
        // 验证带固定底栏拼接时 undo_last 也能逐字节还原上一状态（含底栏）
        let mut st = Stitcher::new(&footer_frames[0], StitchConfig::default()).unwrap();
        st.push_manual(&footer_frames[1]).unwrap();
        assert_eq!(st.last_footer_height(), 80);
        let snap_after_1 = st.image().rgb;
        st.push_manual(&footer_frames[2]).unwrap();
        assert_eq!(st.height(), 1500);
        assert!(st.undo_last());
        assert_eq!(st.height(), 1150);
        assert_eq!(st.image().rgb, snap_after_1);

        // 场景 B：正文仅在中间窄列 x=320..480，左右大白边自动弃权
        let mut narrow_frames = Vec::new();
        for off in [0usize, 350, 700] {
            let mut f = frame_from(&page, w, h, off);
            paint_rect(&mut f, 0..800, 0..320, [255, 255, 255]);
            paint_rect(&mut f, 0..800, 480..800, [255, 255, 255]);
            narrow_frames.push(f);
        }
        let (out_n, rep_n) = stitch_frames(&narrow_frames, &StitchConfig::default()).unwrap();
        assert_eq!(rep_n.stop_reason, "exhausted");
        assert_eq!(rep_n.deltas, vec![350, 350]);
        assert_eq!(out_n.h, 1500);
    }

    #[test]
    fn fixed_overlay_pollutes_one_band_but_median_holds() {
        let (w, h) = (320, 300);
        let page = make_page(w, 1400, 23);
        let mut a = frame_from(&page, w, h, 0);
        let mut b = frame_from(&page, w, h, 55);
        // 视口右下角的固定悬浮按钮，正好压住第 3 条锚带
        paint_rect(&mut a, 240..300, 200..300, [12, 200, 240]);
        paint_rect(&mut b, 240..300, 200..300, [12, 200, 240]);

        let (d, _, pb) = estimate_delta(&a, &b, &StitchConfig::default()).unwrap();
        assert_eq!(d, 55);
        assert!(pb.iter().any(|(x, _)| *x != 55), "应有锚带被污染：{pb:?}");
    }

    #[test]
    fn bottom_detection_stops_on_repeated_frames() {
        let (w, h) = (320, 300);
        let page = make_page(w, 1400, 31);
        let offsets = [0usize, 60, 120, 180, 180, 180];
        let frames: Vec<Frame> = offsets.iter().map(|&o| frame_from(&page, w, h, o)).collect();
        let (out, rep) = stitch_frames(&frames, &StitchConfig::default()).unwrap();
        assert_eq!(rep.stop_reason, "bottom");
        assert_eq!(out.h, 180 + h, "末尾重复帧不应被追加");
    }

    #[test]
    fn manual_pause_and_reverse_do_not_finish_or_consume_frame_limit() {
        let (w, h) = (32, 300);
        let page = make_page(w, 900, 315);
        let first = frame_from(&page, w, h, 0);
        let mut acc = Stitcher::new(&first, StitchConfig { max_frames: 4, ..Default::default() }).unwrap();
        for _ in 0..12 { acc.push_manual(&first).unwrap(); }
        assert!(!acc.is_done());
        assert_eq!(acc.frames(), 1);
        acc.push_manual(&frame_from(&page, w, h, 60)).unwrap();
        // 回滚和变化过大的帧不破坏最近接受帧，也不因反复尝试提前结束。
        let noise = Frame::from_rgb(w, h, make_page(w, h, 999)).unwrap();
        for _ in 0..12 {
            acc.push_manual(&first).unwrap();
            acc.push_manual(&noise).unwrap();
        }
        assert!(!acc.is_done());
        acc.push_manual(&frame_from(&page, w, h, 120)).unwrap();
        assert!(!acc.is_done());
        acc.push_manual(&frame_from(&page, w, h, 180)).unwrap();
        let (out, report) = acc.finish();
        assert_eq!(report.stop_reason, "max_frames");
        assert_eq!(out.rgb, page[..(h + 180) * w * 3]);
    }

    #[test]
    fn switching_from_manual_back_to_auto_restores_bottom_detection() {
        let first = frame_from(&make_page(32, 300, 45), 32, 300, 0);
        let mut acc = Stitcher::new(&first, StitchConfig::default()).unwrap();
        for _ in 0..4 { acc.push_manual(&first).unwrap(); }
        assert!(!acc.is_done());
        acc.push(&first).unwrap();
        assert!(!acc.is_done());
        acc.push(&first).unwrap();
        assert!(acc.is_done());
        assert_eq!(acc.finish().1.stop_reason, "bottom");
    }

    #[test]
    fn undo_waits_for_scroll_back_then_rebuilds_exact_pixels() {
        let (w, h) = (32, 300);
        let page = make_page(w, 1000, 293);
        let mut acc = Stitcher::new(&frame_from(&page, w, h, 0), StitchConfig::default()).unwrap();
        acc.push_manual(&frame_from(&page, w, h, 60)).unwrap();
        acc.push_manual(&frame_from(&page, w, h, 120)).unwrap();
        assert_eq!(acc.height(), 420);
        assert!(acc.undo_last());
        assert_eq!(acc.height(), 360);
        // 当前页面还在被撤回的位置，重复抓到也不能直接把坏段加回来。
        acc.push_manual(&frame_from(&page, w, h, 120)).unwrap();
        assert!(acc.needs_alignment()); assert_eq!(acc.height(), 360);
        acc.push_manual(&frame_from(&page, w, h, 60)).unwrap();
        assert!(!acc.needs_alignment());
        acc.push_manual(&frame_from(&page, w, h, 90)).unwrap();
        acc.push_manual(&frame_from(&page, w, h, 150)).unwrap();
        assert_eq!(acc.preview_rows(0, w).rgb, page[..450 * w * 3]);
        let (out, report) = acc.finish();
        assert_eq!(out.rgb, page[..450 * w * 3]);
        assert_eq!(report.deltas, vec![60, 30, 60]);
    }

    #[test]
    fn undo_allows_overscrolling_above_seam_then_resumes_pixel_exact() {
        let (w, h) = (32, 300);
        let page = make_page(w, 1000, 517);
        let mut acc = Stitcher::new(&frame_from(&page, w, h, 0), StitchConfig::default()).unwrap();
        acc.push_manual(&frame_from(&page, w, h, 80)).unwrap();
        acc.push_manual(&frame_from(&page, w, h, 160)).unwrap();
        assert_eq!(acc.height(), 460);
        assert!(acc.undo_last());
        assert_eq!(acc.height(), 380);
        assert!(acc.needs_alignment());
        // 仍停在被撤回的 160px 位置时保持等待，不把坏段加回来
        acc.push_manual(&frame_from(&page, w, h, 160)).unwrap();
        assert!(acc.needs_alignment());
        assert_eq!(acc.height(), 380);
        // 真实滚轮向上滚过了头（回到 25px，比接缝 80px 高 55px），立即解除对齐等待
        acc.push_manual(&frame_from(&page, w, h, 25)).unwrap();
        assert!(!acc.needs_alignment());
        assert_eq!(acc.height(), 380);
        // 向下滚到 55px（仍在接缝 80px 上方），不重复追加已有像素
        acc.push_manual(&frame_from(&page, w, h, 55)).unwrap();
        assert_eq!(acc.height(), 380);
        // 越过接缝滚到 130px，精准只补 80..130 的 50 行
        acc.push_manual(&frame_from(&page, w, h, 130)).unwrap();
        let (out, report) = acc.finish();
        assert_eq!(out.h, 430);
        assert_eq!(out.rgb, page[..430 * w * 3]);
        assert_eq!(report.deltas, vec![80, 50]);
    }

    #[test]
    fn undo_at_capture_limit_restores_capacity_and_requires_realignment() {
        let (w, h) = (32, 300);
        let page = make_page(w, 900, 816);
        for (cfg, reason, expected_height, last_delta) in [
            (StitchConfig { max_height: 385, ..Default::default() }, "max_height", 385, 25),
            (StitchConfig { max_frames: 3, ..Default::default() }, "max_frames", 390, 30),
        ] {
            let mut acc = Stitcher::new(&frame_from(&page, w, h, 0), cfg).unwrap();
            acc.push_manual(&frame_from(&page, w, h, 60)).unwrap();
            acc.push_manual(&frame_from(&page, w, h, 120)).unwrap();
            assert!(acc.is_done(), "{reason}: should reach the capture limit");

            assert!(acc.undo_last());
            assert!(!acc.is_done(), "{reason}: undo should allow capture to continue");
            assert_eq!(acc.height(), 360);
            assert_eq!(acc.frames(), 2);
            assert_eq!(acc.accepted_frames(), 2);
            assert!(acc.needs_alignment());
            // 页面还停在撤回段，或出现异常帧时，不能重新追加或耗尽恢复的容量。
            let noise = Frame::from_rgb(w, h, make_page(w, h, 999)).unwrap();
            for frame in [frame_from(&page, w, h, 120), noise] {
                acc.push_manual(&frame).unwrap();
                assert!(acc.needs_alignment());
                assert!(!acc.is_done());
                assert_eq!(acc.height(), 360);
                assert_eq!(acc.frames(), 2);
                assert_eq!(acc.image().rgb, page[..360 * w * 3]);
            }

            acc.push_manual(&frame_from(&page, w, h, 60)).unwrap();
            assert!(!acc.needs_alignment());
            assert_eq!(acc.frames(), 2, "realignment must not consume capture capacity");
            acc.push_manual(&frame_from(&page, w, h, 90)).unwrap();
            assert!(acc.is_done(), "{reason}: resumed capture should respect the limit");
            assert_eq!(acc.frames(), 3);
            assert_eq!(acc.accepted_frames(), 3);
            // 到上限后再来的画面不能改写输出。
            acc.push_manual(&frame_from(&page, w, h, 150)).unwrap();
            let (out, report) = acc.finish();
            assert_eq!(out.h, expected_height);
            assert_eq!(out.rgb, page[..expected_height * w * 3], "{reason}: no duplicated or missing rows");
            assert_eq!(report.deltas, vec![60, last_delta]);
            assert_eq!(report.residuals.len(), 2);
            assert!(report.skipped.is_empty());
            assert_eq!(report.stop_reason, reason);
        }
    }

    #[test]
    fn preview_append_matches_full_preview_and_rejected_frame_keeps_last_good_image() {
        let (w, h) = (64, 300);
        let page = make_page(w, 900, 726);
        let mut acc = Stitcher::new(&frame_from(&page, w, h, 0), StitchConfig::default()).unwrap();
        let first = acc.preview_rows(0, 32);
        let mut cache = crate::core::scroll_preview::ScrollPreview::default();
        cache.update(&acc, true, 0);
        let epoch = cache.epoch;
        let old_height = cache.image.as_ref().unwrap().h;
        acc.push_manual(&frame_from(&page, w, h, 60)).unwrap();
        cache.update(&acc, false, h);
        let (offset, strip) = cache.slice(epoch, old_height).unwrap();
        assert_eq!(offset, old_height);
        assert_eq!(strip, acc.preview_rows(old_height, 720));
        let added = acc.preview_rows(first.h, 32);
        let mut assembled = first.rgb; assembled.extend(added.rgb);
        assert_eq!(assembled, acc.preview_rows(0, 32).rgb);
        let noise = Frame::from_rgb(w, h, make_page(w, h, 999)).unwrap();
        acc.push_manual(&noise).unwrap();
        assert_eq!(assembled, acc.preview_rows(0, 32).rgb);
        assert!(acc.undo_last());
        cache.update(&acc, true, 0);
        assert_eq!(cache.slice(epoch, old_height).unwrap().0, 0);
        assert_eq!(cache.image.as_ref().unwrap().rgb, page[..h * w * 3]);
        assert!(!acc.undo_last());
    }

    #[test]
    fn anomaly_frame_is_skipped_without_breaking_cumulative_delta() {
        let (w, h) = (320, 300);
        let page = make_page(w, 1400, 41);
        let offsets = [0usize, 43, 101, 160, 228];
        let mut frames: Vec<Frame> = offsets.iter().map(|&o| frame_from(&page, w, h, o)).collect();
        frames.insert(3, Frame::from_rgb(w, h, make_page(w, h, 999)).unwrap());

        let (out, rep) = stitch_frames(&frames, &StitchConfig::default()).unwrap();
        assert_eq!(rep.skipped, vec![3]);
        assert_eq!(rep.deltas, vec![43, 58, 59, 68]);
        assert_eq!(out.h, 228 + h);
    }

    #[test]
    fn rejects_mismatched_frames() {
        let (w, h) = (320, 300);
        let page = make_page(w, 900, 5);
        let a = frame_from(&page, w, h, 0);
        let b = Frame::new(160, h);
        assert!(estimate_delta(&a, &b, &StitchConfig::default()).is_err());
    }

    #[test]
    fn blank_and_repeated_patterns_do_not_invent_motion() {
        for width in [1, 7, 32] {
            let white = Frame::from_rgb(width, 300, vec![255; width * 300 * 3]).unwrap();
            let (out, rep) = stitch_frames(&[white.clone(), white.clone(), white], &StitchConfig::default()).unwrap();
            assert_eq!(out.h, 300);
            assert_eq!(rep.stop_reason, "bottom");
            assert!(rep.deltas.is_empty());
        }
    }

    #[test]
    fn height_limit_keeps_contiguous_rows_and_exact_bound() {
        let page = make_page(32, 600, 8);
        let frames = [frame_from(&page, 32, 300, 0), frame_from(&page, 32, 300, 60)];
        let cfg = StitchConfig { max_height: 325, ..Default::default() };
        let (out, rep) = stitch_frames(&frames, &cfg).unwrap();
        assert_eq!(out.rgb, page[..325 * 32 * 3]);
        assert_eq!(rep.deltas, [25]);
        assert_eq!(rep.stop_reason, "max_height");
        let cfg = StitchConfig { max_height: 100, ..Default::default() };
        assert_eq!(stitch_frames(&frames, &cfg).unwrap().0.h, 100);
    }

    #[test]
    fn frame_limit_includes_first_and_rejected_frames() {
        let page = make_page(32, 600, 12);
        let frames = [frame_from(&page, 32, 300, 0), frame_from(&page, 32, 300, 60)];
        let cfg = StitchConfig { max_frames: 1, ..Default::default() };
        let (out, rep) = stitch_frames(&frames, &cfg).unwrap();
        assert_eq!(out.h, 300);
        assert_eq!(rep.stop_reason, "max_frames");
        let mut acc = Stitcher::new(&frames[0], StitchConfig { max_frames: 2, ..Default::default() }).unwrap();
        let unrelated = Frame::from_rgb(32, 300, make_page(32, 300, 800)).unwrap();
        acc.push(&unrelated).unwrap();
        assert!(acc.is_done());
        let (_, rep) = acc.finish();
        assert_eq!(rep.skipped, [1]);
        assert_eq!(rep.stop_reason, "max_frames");
    }

    #[test]
    fn anomaly_interrupts_consecutive_bottom_detection() {
        let first = Frame::from_rgb(32, 300, make_page(32, 300, 41)).unwrap();
        let anomaly = Frame::from_rgb(32, 300, make_page(32, 300, 999)).unwrap();
        let frames = [first.clone(), first.clone(), anomaly, first];
        let (_, rep) = stitch_frames(&frames, &StitchConfig::default()).unwrap();
        assert_eq!(rep.stop_reason, "exhausted");
        assert_eq!(rep.skipped, [2]);
    }

    #[test]
    fn invalid_ipc_sizes_and_config_return_errors_without_panicking() {
        assert!(Frame::from_rgb(0, 10, vec![]).is_err());
        assert!(Frame::from_rgb(usize::MAX, 3, vec![]).is_err());
        for cfg in [
            StitchConfig { band: 0, ..Default::default() },
            StitchConfig { margin: usize::MAX, ..Default::default() },
            StitchConfig { max_frames: 0, ..Default::default() },
            StitchConfig { max_residual: f64::NAN, ..Default::default() },
        ] {
            assert!(estimate_delta_gray(&[], &[], 1, 300, &cfg).is_err());
        }
    }

    #[test]
    fn downward_scroll_into_blank_section_gap_is_not_mistaken_for_reverse_scroll() {
        let (w, h) = (600, 600);
        let mut page = vec![255u8; w * 1200 * 3];
        // 生成带水平文字行的白底文章，并在 y=340..430 与 y=660..750 留出两段 90px 纯白章节间距
        for y in (20..1150).step_by(28) {
            if (340..430).contains(&y) || (660..750).contains(&y) { continue; }
            for ry in y..(y + 12).min(1180) {
                for x in 60..(w - 60) {
                    if (x * 7 + ry * 13) % 5 < 2 {
                        let i = (ry * w + x) * 3;
                        page[i] = 35; page[i + 1] = 38; page[i + 2] = 44;
                    }
                }
            }
        }
        let f0 = frame_from(&page, w, h, 0);
        let mut f1 = frame_from(&page, w, h, 150);
        // 模拟 ClearType 亚像素重绘产生的 2 灰阶微差（使正向 residual > 0，而底部纯白区 rev_res = 0）
        for px in f1.rgb.chunks_exact_mut(3) {
            if px[0] < 200 { px[0] = px[0].saturating_add(2); }
        }
        let mut st = Stitcher::new(&f0, StitchConfig::default()).unwrap();
        let (d, _) = st.push_manual(&f1).unwrap();
        assert_eq!(d, 150, "正常向下滚入章节留白不得被误判为向上回滚丢帧");
        assert_eq!(st.height(), 750);
    }

    #[test]
    fn sticky_footer_undo_does_not_unlock_prematurely_and_max_height_keeps_footer() {
        let (w, h) = (600, 600);
        let page = make_page(w, 2000, 314);
        let make_with_footer = |off: usize| -> Frame {
            let mut f = frame_from(&page, w, h, off);
            paint_rect(&mut f, 520..600, 0..w, [240, 240, 240]);
            f
        };
        let f0 = make_with_footer(0);
        let f1 = make_with_footer(220);
        let f2 = make_with_footer(440);
        let f2_jitter = make_with_footer(446);
        let f_above_seam = make_with_footer(170);

        let mut st = Stitcher::new(&f0, StitchConfig::default()).unwrap();
        st.push_manual(&f1).unwrap();
        st.push_manual(&f2).unwrap();
        assert!(st.undo_last());
        assert!(st.needs_alignment());

        // 仍停在撤回前的下方位置微动时，不得因底部固定底栏 0 残差而误解锁 aligning
        st.push_manual(&f2_jitter).unwrap();
        assert!(st.needs_alignment(), "未滚回接缝前固定底栏不得误解锁 aligning");

        // 真正向上滚过接缝到 off=170 后，穿透固定底栏识别出回滚并解锁 aligning
        st.push_manual(&f_above_seam).unwrap();
        assert!(!st.needs_alignment(), "向上滚过接缝后应正常解锁 aligning");

        // 触及 max_height (take < delta) 时，结果底部 80px 必须保持真实固定底栏
        let cfg_cap = StitchConfig { max_height: 870, ..Default::default() };
        let (out_cap, rep_cap) = stitch_frames(&[f0.clone(), f1.clone(), f2.clone()], &cfg_cap).unwrap();
        assert_eq!(rep_cap.stop_reason, "max_height");
        assert_eq!(rep_cap.deltas, vec![220, 50]);
        assert_eq!(&out_cap.rgb[..790 * w * 3], &page[..790 * w * 3]);
        assert_eq!(&out_cap.rgb[790 * w * 3..870 * w * 3], &f2.rgb[520 * w * 3..600 * w * 3]);

        // 固定底栏在第 3 帧消失时，自动剥离旧底栏并补齐被遮挡的 80px 正文
        let f2_plain = frame_from(&page, w, h, 440);
        let mut st2 = Stitcher::new(&f0, StitchConfig::default()).unwrap();
        st2.push_manual(&f1).unwrap();
        st2.push_manual(&f2_plain).unwrap();
        assert_eq!(st2.height(), 1040);
        assert_eq!(&st2.image().rgb[..], &page[..1040 * w * 3]);
    }
}
