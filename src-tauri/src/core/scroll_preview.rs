//! 实时预览仅缓存缩略像素；消费者漏掉更新时补发缺少的行，撤回时重建。
use super::stitch::{Frame, Stitcher};

#[derive(Default)]
pub struct ScrollPreview {
    pub request_id: u64,
    pub revision: u64,
    pub epoch: u64,
    pub source_width: usize,
    pub source_height: usize,
    pub seam: usize,
    pub image: Option<Frame>,
}

impl ScrollPreview {
    pub fn update(&mut self, stitcher: &Stitcher, reset: bool, seam: usize) {
        let start = if reset { 0 } else { self.image.as_ref().map_or(0, |f| f.h) };
        let strip = stitcher.preview_rows(start, 720);
        if reset || self.image.is_none() {
            self.epoch += 1;
            self.image = Some(strip);
        } else if let Some(image) = &mut self.image {
            image.h += strip.h;
            image.rgb.extend_from_slice(&strip.rgb);
        }
        self.revision += 1;
        self.source_width = stitcher.width();
        self.source_height = stitcher.height();
        self.seam = seam;
    }

    pub fn slice(&self, epoch: u64, height: usize) -> Option<(usize, Frame)> {
        let image = self.image.as_ref()?;
        let offset = if epoch == self.epoch && height <= image.h { height } else { 0 };
        Some((offset, image.rows(offset, image.h)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::stitch::StitchConfig;
    #[test]
    fn late_reader_gets_initial_image_and_reset_invalidates_its_old_height() {
        let frame = Frame::from_rgb(16, 120, vec![31; 16 * 120 * 3]).unwrap();
        let stitcher = Stitcher::new(&frame, StitchConfig::default()).unwrap();
        let mut preview = ScrollPreview::default();
        preview.update(&stitcher, true, 0);
        let (offset, image) = preview.slice(0, 0).unwrap();
        assert_eq!(offset, 0); assert_eq!(image, frame);
        assert_eq!(preview.slice(preview.epoch, 120).unwrap().1.h, 0);
        let old_epoch = preview.epoch;
        preview.update(&stitcher, true, 0);
        assert_eq!(preview.slice(old_epoch, 120).unwrap().1, frame);
    }
}
