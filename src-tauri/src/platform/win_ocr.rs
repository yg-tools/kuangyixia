//! 按需调用系统 Windows.Media.Ocr。不预加载、不常驻模型。

use windows::core::{Interface, HSTRING};
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::Buffer;
use windows::Win32::System::WinRT::{
    IBufferByteAccess, RoInitialize, RO_INIT_MULTITHREADED,
};

use super::{PResult, PlatformError};
use crate::core::split::{split_vertical, OCR_MAX_H, OCR_OVERLAP};
use crate::core::stitch::Frame;

fn err(msg: impl Into<String>) -> PlatformError {
    PlatformError(msg.into())
}

fn ensure_runtime() {
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
}

fn engine() -> windows::core::Result<OcrEngine> {
    for tag in ["zh-Hans-CN", "zh-Hans", "zh-Hant-TW", "zh-Hant", "en-US"] {
        let lang = Language::CreateLanguage(&HSTRING::from(tag))?;
        if OcrEngine::IsLanguageSupported(&lang)? {
            return OcrEngine::TryCreateFromLanguage(&lang);
        }
    }
    OcrEngine::TryCreateFromUserProfileLanguages()
}

fn to_bgra(frame: &Frame) -> Vec<u8> {
    let mut bgra = vec![0u8; frame.w * frame.h * 4];
    for (i, px) in frame.rgb.chunks_exact(3).enumerate() {
        bgra[i * 4] = px[2];
        bgra[i * 4 + 1] = px[1];
        bgra[i * 4 + 2] = px[0];
        bgra[i * 4 + 3] = 255;
    }
    bgra
}

fn buffer_from_bytes(bytes: &[u8]) -> windows::core::Result<windows::Storage::Streams::IBuffer> {
    let len = u32::try_from(bytes.len()).map_err(|_| {
        windows::core::Error::from_hresult(windows::Win32::Foundation::E_BOUNDS)
    })?;
    let buffer = Buffer::Create(len)?;
    buffer.SetLength(len)?;
    unsafe {
        let access: IBufferByteAccess = buffer.cast()?;
        let ptr = access.Buffer()?;
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, len as usize);
    }
    Ok(buffer.cast()?)
}

fn is_cjk(c: char) -> bool {
    matches!(c,
        '\u{3400}'..='\u{4DBF}'
        | '\u{4E00}'..='\u{9FFF}'
        | '\u{F900}'..='\u{FAFF}'
        | '\u{3040}'..='\u{30FF}'
        | '\u{AC00}'..='\u{D7AF}'
        | '\u{20000}'..='\u{2A6DF}'
        | '\u{2A700}'..='\u{2B73F}'
        | '\u{2B740}'..='\u{2B81F}'
        | '\u{2B820}'..='\u{2CEAF}'
    )
}

fn is_fullwidth_punct(c: char) -> bool {
    matches!(c,
        '，' | '。' | '！' | '？' | '、' | '；' | '：' | '（' | '）'
        | '「' | '」' | '『' | '』' | '【' | '】' | '《' | '》'
        | '〈' | '〉' | '〔' | '〕' | '〖' | '〗'
        | '—' | '…' | '·' | '・' | '～'
    ) || ('\u{FF01}'..='\u{FF0F}').contains(&c)
        || ('\u{FF1A}'..='\u{FF20}').contains(&c)
        || ('\u{FF3B}'..='\u{FF40}').contains(&c)
        || ('\u{FF5B}'..='\u{FF65}').contains(&c)
}

fn is_tight_digit(c: char) -> bool {
    c.is_ascii_digit() || ('\u{FF10}'..='\u{FF19}').contains(&c)
}

fn should_drop_space(left: char, right: char) -> bool {
    let tight = |c: char| is_cjk(c) || is_fullwidth_punct(c);
    (tight(left) && tight(right))
        || (tight(left) && is_tight_digit(right))
        || (is_tight_digit(left) && tight(right))
}

/// 删掉中文、全角标点、以及它们和数字之间的空格。
/// 英文单词之间、中文和英文之间的空格留着。
pub fn tidy_cjk_spaces(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() && c != '\n' && c != '\r' {
            let start = i;
            while i < chars.len() {
                let w = chars[i];
                if w.is_whitespace() && w != '\n' && w != '\r' { i += 1; } else { break; }
            }
            let prev = out.chars().next_back();
            let next = chars.get(i).copied();
            if !matches!((prev, next), (Some(p), Some(n)) if should_drop_space(p, n)) {
                for kept in &chars[start..i] { out.push(*kept); }
            }
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

fn text_from_result(result: &windows::Media::Ocr::OcrResult) -> PResult<String> {
    let lines = result.Lines().map_err(|e| err(format!("读取识别行失败：{e}")))?;
    let mut parts = Vec::new();
    for line in &lines {
        let raw = line.Text().map_err(|e| err(format!("读取识别行失败：{e}")))?.to_string();
        let tidy = tidy_cjk_spaces(&raw).trim().to_string();
        if !tidy.is_empty() {
            parts.push(tidy);
        }
    }
    if !parts.is_empty() {
        return Ok(parts.join("\n"));
    }
    let raw = result.Text().map_err(|e| err(format!("读取识别结果失败：{e}")))?.to_string();
    Ok(tidy_cjk_spaces(raw.trim()).trim().to_string())
}

#[inline]
fn luma(r: u8, g: u8, b: u8) -> u8 {
    ((77 * r as u32 + 150 * g as u32 + 29 * b as u32 + 128) >> 8) as u8
}

fn histogram_percentile(hist: &[usize; 256], total: usize, permille: usize) -> u8 {
    if total == 0 {
        return 0;
    }
    let target = (total.saturating_mul(permille) / 1000).min(total.saturating_sub(1));
    let mut acc = 0usize;
    for (val, &count) in hist.iter().enumerate() {
        acc += count;
        if acc > target {
            return val as u8;
        }
    }
    255
}

/// 估计浅色底深色字图像中主要文字行的像素高度（中位数）。
fn estimate_text_line_height(rgb: &[u8], w: usize, h: usize, bg_luma: u8) -> Option<usize> {
    if w < 8 || h < 8 {
        return None;
    }
    let threshold = bg_luma.saturating_sub(36).max(40);
    let min_ink_cols = (w / 240).max(2);
    let max_ink_cols = (w * 62 / 100).max(min_ink_cols + 1);
    let mut row_ink = vec![0usize; h];
    let mut row_trans = vec![0usize; h];
    let mut max_trans = 0usize;
    for y in 0..h {
        let row = &rgb[y * w * 3..(y + 1) * w * 3];
        let mut ink = 0usize;
        let mut trans = 0usize;
        let mut prev_dark = false;
        for px in row.chunks_exact(3) {
            let dark = luma(px[0], px[1], px[2]) < threshold;
            if dark {
                ink += 1;
            }
            if dark != prev_dark {
                trans += 1;
                prev_dark = dark;
            }
        }
        row_ink[y] = ink;
        row_trans[y] = trans;
        if (min_ink_cols..=max_ink_cols).contains(&ink) && trans > max_trans {
            max_trans = trans;
        }
    }
    // 真实多字文本行具备密集的水平笔画交替（>=6 次），借此过滤卡片竖边框、引用竖条、表格竖线在行间空白处造成的跨行粘连
    let need_trans = if max_trans >= 8 { 6 } else { 0 };
    let mut core_ink = vec![false; h];
    for y in 0..h {
        core_ink[y] = (min_ink_cols..=max_ink_cols).contains(&row_ink[y]) && row_trans[y] >= need_trans;
    }
    let mut has_ink = core_ink.clone();
    for y in 0..h {
        if !core_ink[y] && (min_ink_cols..=max_ink_cols).contains(&row_ink[y]) {
            if (y > 0 && core_ink[y - 1]) || (y + 1 < h && core_ink[y + 1]) {
                has_ink[y] = true;
            }
        }
    }
    for y in 1..h.saturating_sub(1) {
        if !has_ink[y] && has_ink[y - 1] && has_ink[y + 1] {
            has_ink[y] = true;
        }
    }
    let max_valid = (h * 4 / 5).max(16).min(160);
    let mut heights = Vec::new();
    let mut y = 0usize;
    while y < h {
        if !has_ink[y] {
            y += 1;
            continue;
        }
        let start = y;
        while y < h && has_ink[y] {
            y += 1;
        }
        let bh = y - start;
        if (6..=max_valid).contains(&bh) {
            heights.push(bh);
        }
    }
    if heights.is_empty() {
        return None;
    }
    heights.sort_unstable();
    Some(heights[heights.len() / 2])
}

/// 保真预处理：
/// 1. 暗底图（灰度中位数 < 115 且非大片亮底混合图）做无损全动态范围反相 `255 - rgb`，
///    完整保留 ClearType / 抗锯齿灰阶过渡，避免硬截断导致汉字左右拆裂或 `ll -> II`；
/// 2. 按实测文字行高将过小（< 20px）或过大（> 36px）字号平滑缩放到系统 OCR 约 28px 甜区；
/// 3. 四周补齐同底色 16px 留白，防止贴边首尾字漏检。
#[derive(Clone, Copy, Debug)]
pub(crate) struct OcrPrepPlan {
    pub invert: bool,
    pub bg_luma: u8,
    pub scale: f64,
    pub pad: usize,
}

/// 在切段前对整张图做一次全局规划，保证各分片共享完全一致的反相与字号缩放比，
/// 同时把输出宽高严格约束在系统 `OcrEngine::MaxImageDimension` 之内。
pub(crate) fn plan_ocr_preprocess(frame: &Frame, max_dim: usize) -> OcrPrepPlan {
    let (w, h) = (frame.w, frame.h);
    if w == 0 || h == 0 {
        return OcrPrepPlan { invert: false, bg_luma: 255, scale: 1.0, pad: 0 };
    }
    let row_step = (h / 2048).max(1);
    let mut hist = [0usize; 256];
    let mut bright_count = 0usize;
    let mut sampled_pixels = 0usize;
    let mut y = 0usize;
    while y < h {
        let row = &frame.rgb[y * w * 3..(y + 1) * w * 3];
        for px in row.chunks_exact(3) {
            let lum = luma(px[0], px[1], px[2]);
            hist[lum as usize] += 1;
            if lum > 180 {
                bright_count += 1;
            }
            sampled_pixels += 1;
        }
        y += row_step;
    }
    let global_med = histogram_percentile(&hist, sampled_pixels, 500);
    let invert = global_med < 115 && bright_count * 4 < sampled_pixels;
    let bg_luma = if invert { 255u8 - global_med } else { global_med };

    let sample_h = h.min(2400);
    let sample_bytes = sample_h * w * 3;
    let sample_norm: Vec<u8> = if invert {
        frame.rgb[..sample_bytes].iter().map(|&v| 255u8 - v).collect()
    } else {
        frame.rgb[..sample_bytes].to_vec()
    };
    let raw_scale = match estimate_text_line_height(&sample_norm, w, sample_h, bg_luma) {
        Some(lh) if lh < 18 => (28.0 / lh as f64).clamp(1.5, 2.5),
        Some(lh) if lh >= 40 => (28.0 / lh as f64).clamp(0.5, 0.8),
        _ => 1.0,
    };

    let pad = 16usize;
    let max_body = max_dim.saturating_sub(pad * 2).max(128);
    let max_w_scale = max_body as f64 / w.max(1) as f64;
    let scale = raw_scale.min(max_w_scale).max(0.1);
    OcrPrepPlan { invert, bg_luma, scale, pad }
}

pub(crate) fn apply_ocr_preprocess(frame: &Frame, plan: &OcrPrepPlan, max_dim: usize) -> Frame {
    let (w, h) = (frame.w, frame.h);
    if w == 0 || h == 0 {
        return frame.clone();
    }
    let normalized: Vec<u8> = if plan.invert {
        frame.rgb.iter().map(|&v| 255u8 - v).collect()
    } else {
        frame.rgb.clone()
    };

    let pad = plan.pad;
    let max_body = max_dim.saturating_sub(pad * 2).max(64);
    let eff_scale = plan.scale
        .min(max_body as f64 / w.max(1) as f64)
        .min(max_body as f64 / h.max(1) as f64);
    let target_w = ((w as f64 * eff_scale).round() as usize).clamp(1, max_body);
    let target_h = ((h as f64 * eff_scale).round() as usize).clamp(1, max_body);
    let need_resize = (eff_scale - 1.0).abs() > 0.08 || w > max_body || h > max_body;
    let (body_w, body_h, body_rgb) = if need_resize {
        if let (Ok(wu), Ok(hu)) = (u32::try_from(w), u32::try_from(h)) {
            if let Some(src) = image::RgbImage::from_raw(wu, hu, normalized.clone()) {
                let filter = if eff_scale < 1.0 {
                    image::imageops::FilterType::Lanczos3
                } else {
                    image::imageops::FilterType::CatmullRom
                };
                let resized = image::imageops::resize(&src, target_w as u32, target_h as u32, filter);
                (target_w, target_h, resized.into_raw())
            } else {
                (w, h, normalized)
            }
        } else {
            (w, h, normalized)
        }
    } else {
        (w, h, normalized)
    };

    let pad_fill = plan.bg_luma.max(235);
    let out_w = body_w + pad * 2;
    let out_h = body_h + pad * 2;
    let mut padded = vec![pad_fill; out_w * out_h * 3];
    for y in 0..body_h {
        let src_off = y * body_w * 3;
        let dst_off = ((y + pad) * out_w + pad) * 3;
        padded[dst_off..dst_off + body_w * 3]
            .copy_from_slice(&body_rgb[src_off..src_off + body_w * 3]);
    }
    Frame { w: out_w, h: out_h, rgb: padded }
}

#[cfg(test)]
pub(crate) fn preprocess_for_ocr(frame: &Frame) -> Frame {
    let plan = plan_ocr_preprocess(frame, 10_000);
    apply_ocr_preprocess(frame, &plan, 10_000)
}

/// 根据计划缩放比反推分片高度（预留尾段合并 5/4 余量），确保每个分片放大补边后都不超限。
pub(crate) fn planned_chunk_geometry(scale: f64, max_dim: usize) -> (usize, usize) {
    let max_body_h = max_dim.saturating_sub(32).min(3500).max(400);
    let safe_merged_h = max_body_h * 4 / 5;
    let eff = scale.max(0.5);
    let chunk_h = ((safe_merged_h as f64 / eff).floor() as usize).clamp(320, OCR_MAX_H);
    let overlap = ((OCR_OVERLAP as f64 / eff.max(1.0)).round() as usize).clamp(32, OCR_OVERLAP);
    (chunk_h, overlap.min(chunk_h / 3))
}

fn run_ocr_bitmap(ocr: &OcrEngine, frame: &Frame) -> PResult<String> {
    let w_i32 = i32::try_from(frame.w).map_err(|_| err("图像宽度超出识别范围"))?;
    let h_i32 = i32::try_from(frame.h).map_err(|_| err("图像高度超出识别范围"))?;
    let bgra = to_bgra(frame);
    let buffer = buffer_from_bytes(&bgra).map_err(|e| err(format!("准备图像缓冲失败：{e}")))?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &buffer,
        BitmapPixelFormat::Bgra8,
        w_i32,
        h_i32,
    )
    .map_err(|e| err(format!("创建识别图像失败：{e}")))?;
    let result = ocr
        .RecognizeAsync(&bitmap)
        .map_err(|e| err(format!("启动识别失败：{e}")))?
        .get()
        .map_err(|e| err(format!("识别失败：{e}")))?;
    text_from_result(&result)
}

fn recognize_chunk(
    ocr: &OcrEngine, part: &Frame, plan: &OcrPrepPlan, max_dim: usize,
) -> PResult<String> {
    if part.w == 0 || part.h == 0 {
        return Ok(String::new());
    }
    let prepared = apply_ocr_preprocess(part, plan, max_dim);
    match run_ocr_bitmap(ocr, &prepared) {
        Ok(primary) if !primary.trim().is_empty() => return Ok(primary),
        Ok(_) if part.w > max_dim || part.h > max_dim => return Ok(String::new()),
        Ok(_) => {}
        Err(e) if part.w > max_dim || part.h > max_dim => return Err(e),
        Err(_) => {}
    }
    run_ocr_bitmap(ocr, part)
}

/// 识别整张图。过长时按统一规划的条带高度切段识别，重叠带按行去重。
pub fn recognize(frame: &Frame) -> PResult<(String, u32)> {
    if frame.w == 0 || frame.h == 0 {
        return Ok((String::new(), 1));
    }
    ensure_runtime();
    let ocr = engine().map_err(|e| err(format!("无法创建识别引擎：{e}")))?;
    let max_dim = OcrEngine::MaxImageDimension().unwrap_or(4096).max(512) as usize;
    let plan = plan_ocr_preprocess(frame, max_dim);
    let (chunk_h, overlap) = planned_chunk_geometry(plan.scale, max_dim);

    let parts = if frame.h > chunk_h {
        split_vertical(frame, chunk_h, overlap)
    } else {
        vec![frame.clone()]
    };
    let n = parts.len().max(1) as u32;
    let mut acc = String::new();
    for part in &parts {
        let text = recognize_chunk(&ocr, part, &plan, max_dim)?;
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        acc = join_ocr_texts(&acc, trimmed);
    }
    Ok((acc, n))
}

/// 丢掉下一段开头与上一段末尾相同的行，避免 overlap 把同一行贴两次。
pub fn join_ocr_texts(acc: &str, next: &str) -> String {
    if acc.is_empty() {
        return next.to_string();
    }
    if next.is_empty() {
        return acc.to_string();
    }
    let prev: Vec<&str> = acc.lines().collect();
    let incoming: Vec<&str> = next.lines().collect();
    let max = prev.len().min(incoming.len()).min(12);
    let mut drop = 0usize;
    for n in (1..=max).rev() {
        if prev[prev.len() - n..] == incoming[..n] {
            drop = n;
            break;
        }
    }
    let rest = incoming[drop..].join("\n");
    if rest.is_empty() {
        acc.to_string()
    } else {
        format!("{acc}\n{rest}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::stitch::Frame;

    #[test]
    fn white_and_dark_blank_images_do_not_panic_or_invent_text() {
        for fill in [255u8, 18u8, 0u8] {
            let frame = Frame::from_rgb(96, 48, vec![fill; 96 * 48 * 3]).unwrap();
            let (text, _n) = recognize(&frame).expect("系统 OCR 应可用");
            assert!(text.trim().chars().count() < 16, "空白图(fill={fill})不应识别出文字：{text:?}");
        }
    }

    #[test]
    fn dark_preprocess_inverts_to_white_paper_and_scales_by_line_height() {
        let mut rgb = vec![24u8; 120 * 60 * 3];
        // 暗底上 10px 高的亮蓝色小字行 RGB(40, 110, 235)，应触发放大 (28/10 -> clamp 2.5x = 300x150) + 32px 白边
        for y in 20..30 {
            for x in 30..50 {
                let i = (y * 120 + x) * 3;
                rgb[i] = 40;
                rgb[i + 1] = 110;
                rgb[i + 2] = 235;
            }
        }
        let frame = Frame::from_rgb(120, 60, rgb).unwrap();
        let out = preprocess_for_ocr(&frame);
        assert_eq!((out.w, out.h), (332, 182));
        // 暗底 24 反相后为柔和浅底 231，外圈补 >=235 浅白边
        assert!(out.rgb[0] >= 235);
        let bg_sample = ((16 + 5) * out.w + (16 + 5)) * 3;
        assert_eq!(&out.rgb[bg_sample..bg_sample + 3], &[231, 231, 231]);
        // 亮笔画 (40, 110, 235) 反相后蓝通道变为 20，亮度明显低于背景
        let fg_sample = ((16 + 62) * out.w + (16 + 100)) * 3;
        assert!(luma(out.rgb[fg_sample], out.rgb[fg_sample + 1], out.rgb[fg_sample + 2]) < 160);
    }

    #[test]
    fn tidy_drops_cjk_spaces_and_keeps_english() {
        assert_eq!(tidy_cjk_spaces("框 一 下 123"), "框一下123");
        assert_eq!(tidy_cjk_spaces("Hello KYX 456"), "Hello KYX 456");
        assert_eq!(tidy_cjk_spaces("识别 OK"), "识别 OK");
        assert_eq!(tidy_cjk_spaces("你 好 ， 世 界 。"), "你好，世界。");
        assert_eq!(tidy_cjk_spaces("123 456"), "123 456");
        assert_eq!(tidy_cjk_spaces("你  好"), "你好");
    }

    #[test]
    fn join_drops_overlapping_lines() {
        let acc = join_ocr_texts("第一行\n第二行\n接缝", "接缝\n第三行");
        assert_eq!(acc, "第一行\n第二行\n接缝\n第三行");
        assert_eq!(join_ocr_texts("", "只有一段"), "只有一段");
        assert_eq!(join_ocr_texts("已有", ""), "已有");
    }

    #[test]
    #[ignore]
    fn ocr_reads_chinese_probe_image() {
        let path = std::env::temp_dir().join("kyx_ocr_probe.png");
        let bytes = std::fs::read(&path).unwrap_or_else(|_| panic!("缺少探测图 {}", path.display()));
        let img = image::load_from_memory(&bytes).unwrap().to_rgb8();
        let (w, h) = img.dimensions();
        let frame = Frame::from_rgb(w as usize, h as usize, img.into_raw()).unwrap();
        let (text, _n) = recognize(&frame).expect("识别探测图失败");
        assert!(
            text.contains("框") || text.contains("123") || text.contains("一下"),
            "识别结果不含预期文字：{text:?}"
        );
    }

    fn load_probe(name: &str) -> Frame {
        let path = std::env::temp_dir().join("kyx-ocr-probes").join(name);
        let bytes = std::fs::read(&path).unwrap_or_else(|_| panic!("缺少探测图 {}", path.display()));
        let img = image::load_from_memory(&bytes).unwrap().to_rgb8();
        let (w, h) = img.dimensions();
        Frame::from_rgb(w as usize, h as usize, img.into_raw()).unwrap()
    }

    #[test]
    #[ignore]
    fn ocr_reads_zh_en_dark_and_long_probes() {
        let cases = [
            ("zh.png", &["框", "123"] as &[&str]),
            ("en.png", &["Hello", "KYX", "456"]),
            ("dark.png", &["识别深色", "Hello"]),
            ("long.png", &["LONG-START", "LONG-END"]),
        ];
        let mut failed = Vec::new();
        for (name, needles) in cases {
            let frame = load_probe(name);
            match recognize(&frame) {
                Ok((text, n)) => {
                    eprintln!("OCR {name} h={} segments={n} lines={} text={text:?}", frame.h, text.lines().count());
                    for needle in needles {
                        if !text.contains(needle) {
                            failed.push(format!("{name} 缺少 {needle:?}：{text:?}"));
                        }
                    }
                    if name == "zh.png" {
                        if !text.contains("框一下") {
                            failed.push(format!("zh.png 中文空格还在：{text:?}"));
                        }
                        if text.contains("框 一") {
                            failed.push(format!("zh.png 仍有「框 一」：{text:?}"));
                        }
                    }
                    if name == "long.png" {
                        if text.lines().count() < 8 {
                            failed.push(format!("long.png 换行丢了，只有 {} 行：{text:?}", text.lines().count()));
                        }
                        if text.contains("长 图") {
                            failed.push(format!("long.png 中文空格还在：{text:?}"));
                        }
                    }
                    if name == "en.png" && !text.contains("Hello KYX") && !text.contains("Hello") {
                        failed.push(format!("en.png 英文被粘在一起：{text:?}"));
                    }
                }
                Err(e) => failed.push(format!("{name} 识别失败：{e}")),
            }
        }
        assert!(failed.is_empty(), "{}", failed.join("\n"));
    }

    #[test]
    fn tall_small_font_image_uses_consistent_upscale_across_all_chunks_within_max_dim() {
        let (w, h) = (800, 3200);
        let mut rgb = vec![24u8; w * h * 3];
        // 在暗底长图上铺设 10px 高的小字行，验证切段后每段均执行相同的 2.5x 放大且不超过 max_dim(4096)
        for y in (40..3120).step_by(34) {
            for ry in y..(y + 10) {
                for x in 60..360 {
                    let i = (ry * w + x) * 3;
                    rgb[i] = 220; rgb[i + 1] = 225; rgb[i + 2] = 235;
                }
            }
        }
        let frame = Frame::from_rgb(w, h, rgb).unwrap();
        let max_dim = 4096usize;
        let plan = plan_ocr_preprocess(&frame, max_dim);
        assert!(plan.invert);
        assert!((plan.scale - 2.5).abs() < 1e-6);
        let (chunk_h, overlap) = planned_chunk_geometry(plan.scale, max_dim);
        let parts = split_vertical(&frame, chunk_h, overlap);
        assert!(parts.len() >= 3);
        for p in &parts {
            let out = apply_ocr_preprocess(p, &plan, max_dim);
            assert!(out.w <= max_dim && out.h <= max_dim, "分片尺寸超限: {}x{}", out.w, out.h);
            assert!(out.h > p.h * 2, "长图小字分片必须真正执行放大: in={} out={}", p.h, out.h);
        }

        // 临界超宽图 (4080px, max_dim=4096) 自动缩入 max_dim，不越界
        let wide = Frame::from_rgb(4080, 80, vec![250u8; 4080 * 80 * 3]).unwrap();
        let wide_plan = plan_ocr_preprocess(&wide, max_dim);
        let wide_out = apply_ocr_preprocess(&wide, &wide_plan, max_dim);
        assert!(wide_out.w <= max_dim && wide_out.h <= max_dim);
    }

    #[test]
    fn bordered_blockquote_cards_do_not_merge_lines_into_false_downscale() {
        let (w, h) = (600, 240);
        let mut rgb = vec![255u8; w * h * 3];
        // 72px 高的引用卡片左侧竖条 (x=100..112) + 右侧边框 (x=500..502)
        for y in 30..102 {
            for x in (100..112).chain(500..502) {
                let i = (y * w + x) * 3;
                rgb[i] = 37; rgb[i + 1] = 99; rgb[i + 2] = 235;
            }
        }
        // 卡片内两行真实的 20px 正文（带正常字间空隙交替）
        for &(y0, y1) in &[(38usize, 58usize), (72usize, 92usize)] {
            for y in y0..y1 {
                for g in 0..10 {
                    let x_start = 130 + g * 26;
                    for x in x_start..(x_start + 14) {
                        let i = (y * w + x) * 3;
                        rgb[i] = 20; rgb[i + 1] = 24; rgb[i + 2] = 32;
                    }
                }
            }
        }
        let frame = Frame::from_rgb(w, h, rgb).unwrap();
        let plan = plan_ocr_preprocess(&frame, 10_000);
        assert!(!plan.invert);
        assert!(
            (plan.scale - 1.0).abs() < 1e-6,
            "带竖条边框的正常卡片文字不应被误判为 72px 巨字缩小，实得 scale={}",
            plan.scale
        );
    }
}
