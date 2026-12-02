//! F1 定格帧：预览用无压缩位图传输，输出始终裁剪同一份原始像素。
use super::Frame;

pub struct Snapshot {
    pub id: u64,
    pub origin: (i32, i32),
    pub frame: Frame,
}

impl Snapshot {
    pub fn crop(&self, x: usize, y: usize, w: usize, h: usize) -> Result<Frame, String> {
        if w == 0 || h == 0 || x.checked_add(w).filter(|v| *v <= self.frame.w).is_none()
            || y.checked_add(h).filter(|v| *v <= self.frame.h).is_none() {
            return Err("定格帧裁剪区域越界".into());
        }
        let mut rgb = Vec::with_capacity(w * h * 3);
        for row in y..y + h {
            let start = (row * self.frame.w + x) * 3;
            rgb.extend_from_slice(&self.frame.rgb[start..start + w * 3]);
        }
        Frame::from_rgb(w, h, rgb).map_err(|e| e.to_string())
    }

    pub fn preview_bmp(&self) -> Result<Vec<u8>, String> {
        let frame = &self.frame;
        let stride = frame.w.checked_mul(3).and_then(|n| n.checked_add(3)).map(|n| n & !3)
            .ok_or("预览尺寸溢出")?;
        let length = stride.checked_mul(frame.h).and_then(|n| n.checked_add(54))
            .filter(|n| *n <= u32::MAX as usize).ok_or("预览过大")?;
        let mut bmp = vec![0; length];
        bmp[0..2].copy_from_slice(b"BM");
        bmp[2..6].copy_from_slice(&(length as u32).to_le_bytes());
        bmp[10..14].copy_from_slice(&54u32.to_le_bytes());
        bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
        bmp[18..22].copy_from_slice(&(frame.w as i32).to_le_bytes());
        bmp[22..26].copy_from_slice(&(-(frame.h as i32)).to_le_bytes());
        bmp[26..28].copy_from_slice(&1u16.to_le_bytes());
        bmp[28..30].copy_from_slice(&24u16.to_le_bytes());
        for y in 0..frame.h {
            let source = &frame.rgb[y * frame.w * 3..(y + 1) * frame.w * 3];
            let target = &mut bmp[54 + y * stride..54 + y * stride + frame.w * 3];
            for (rgb, bgr) in source.chunks_exact(3).zip(target.chunks_exact_mut(3)) {
                bgr.copy_from_slice(&[rgb[2], rgb[1], rgb[0]]);
            }
        }
        Ok(bmp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Snapshot {
        Snapshot { id: 1, origin: (-1920, 0), frame: Frame::from_rgb(2, 2,
            vec![255,0,0, 0,255,0, 0,0,255, 255,255,255]).unwrap() }
    }
    #[test]
    fn bitmap_preserves_top_down_pixels_and_row_padding() {
        let bmp = sample().preview_bmp().unwrap();
        assert_eq!(&bmp[..2], b"BM");
        assert_eq!(bmp.len(), 70);
        assert_eq!(i32::from_le_bytes(bmp[22..26].try_into().unwrap()), -2);
        assert_eq!(&bmp[54..62], &[0,0,255, 0,255,0, 0,0]);
        assert_eq!(&bmp[62..70], &[255,0,0, 255,255,255, 0,0]);
    }
    #[test]
    fn crops_original_capture_and_rejects_invalid_edges() {
        let snapshot = sample();
        assert_eq!(snapshot.crop(1, 0, 1, 2).unwrap().rgb, vec![0,255,0,255,255,255]);
        assert!(snapshot.crop(2, 0, 1, 1).is_err());
        assert!(snapshot.crop(usize::MAX, 0, 1, 1).is_err());
        assert!(snapshot.crop(0, 0, 0, 1).is_err());
    }
}
