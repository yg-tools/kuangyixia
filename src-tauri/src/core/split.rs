//! 长图按高度切段。分享和 OCR 共用，不改拼接算法。

use super::stitch::Frame;

/// 聊天软件较容易一次收下的高度。超过则提供「分段复制」。
pub const SHARE_MAX_H: usize = 2400;
/// Windows OCR 单张过大会失败或变慢，按此切段。
pub const OCR_MAX_H: usize = 2000;
pub const OCR_OVERLAP: usize = 64;

/// 按高度切段。`overlap` 只让相邻段共用顶部若干行，分享场景传 0。
pub fn split_vertical(frame: &Frame, max_h: usize, overlap: usize) -> Vec<Frame> {
    if frame.w == 0 || frame.h == 0 {
        return Vec::new();
    }
    if max_h == 0 || frame.h <= max_h {
        return vec![frame.clone()];
    }
    let step = max_h.saturating_sub(overlap).max(1);
    let mut ranges = Vec::new();
    let mut y = 0usize;
    while y < frame.h {
        let end = (y + max_h).min(frame.h);
        ranges.push((y, end));
        if end >= frame.h {
            break;
        }
        y += step;
    }
    // 刚过阈值时末段可能只有 1px。余数不到 max_h/4 则并入上一段。
    let min_tail = max_h / 4;
    if ranges.len() >= 2 {
        if let Some(&(a, b)) = ranges.last() {
            if b.saturating_sub(a) < min_tail {
                ranges.pop();
                if let Some(prev) = ranges.last_mut() {
                    prev.1 = frame.h;
                }
            }
        }
    }
    ranges
        .into_iter()
        .map(|(a, b)| frame.rows(a, b))
        .filter(|p| p.h > 0)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: usize, h: usize, rgb: [u8; 3]) -> Frame {
        let mut data = Vec::with_capacity(w * h * 3);
        for _ in 0..w * h {
            data.extend_from_slice(&rgb);
        }
        Frame::from_rgb(w, h, data).unwrap()
    }

    #[test]
    fn short_image_stays_one_piece() {
        let f = solid(4, 10, [1, 2, 3]);
        let parts = split_vertical(&f, 2400, 0);
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0], f);
    }

    #[test]
    fn empty_frame_is_ignored() {
        let f = Frame { w: 3, h: 0, rgb: vec![] };
        assert!(split_vertical(&f, 100, 0).is_empty());
    }

    #[test]
    fn exact_max_height_is_not_split() {
        let f = solid(2, 100, [9, 8, 7]);
        assert_eq!(split_vertical(&f, 100, 0).len(), 1);
    }

    #[test]
    fn splits_without_overlap_cover_the_original() {
        let mut rgb = Vec::new();
        for y in 0..5000u16 {
            for _ in 0..3 {
                let v = (y % 251) as u8;
                rgb.extend_from_slice(&[v, v, v]);
            }
        }
        let f = Frame::from_rgb(3, 5000, rgb).unwrap();
        let parts = split_vertical(&f, 2400, 0);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].h, 2400);
        assert_eq!(parts[1].h, 2600);
        let mut joined = Vec::new();
        for p in &parts {
            joined.extend_from_slice(&p.rgb);
        }
        assert_eq!(joined, f.rgb);
    }

    #[test]
    fn just_over_threshold_stays_one_piece() {
        let f = solid(2, 2401, [1, 2, 3]);
        let parts = split_vertical(&f, 2400, 0);
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].h, 2401);
    }

    #[test]
    fn overlap_reuses_boundary_rows() {
        let f = solid(1, 100, [10, 20, 30]);
        let parts = split_vertical(&f, 60, 10);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].h, 60);
        assert_eq!(parts[1].h, 50);
    }
}
