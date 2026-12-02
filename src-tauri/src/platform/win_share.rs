//! Windows 复制增强：剪贴板同时写入位图和 PNG 文件，方便粘贴到微信等只收文件的窗口。
//! 不常驻监听剪贴板；只在用户点复制时写一次临时文件。

use std::fs;
use std::io::Cursor;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::time::Duration;

use super::{PResult, PlatformError};
use crate::core::stitch::Frame;

fn err(msg: impl Into<String>) -> PlatformError {
    PlatformError(msg.into())
}

pub fn encode_png(frame: &Frame) -> Result<Vec<u8>, String> {
    let img = image::RgbImage::from_raw(frame.w as u32, frame.h as u32, frame.rgb.clone())
        .ok_or_else(|| "图像缓冲尺寸不匹配".to_string())?;
    let mut buf = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img)
        .write_to(&mut buf, image::ImageFormat::Png)
        .map_err(|e| format!("编码 PNG 失败：{e}"))?;
    Ok(buf.into_inner())
}

pub fn local_stamp() -> String {
    unsafe {
        let mut t = SYSTEMTIME::default();
        GetLocalTime(&mut t);
        format!(
            "{:04}{:02}{:02}_{:02}{:02}{:02}",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
        )
    }
}

pub fn save_stamp_name() -> String {
    format!("KYX_{}.png", local_stamp())
}

pub fn clip_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("KYX")
        .join("clip")
}

fn clip_stamp() -> String {
    unsafe {
        let mut t = SYSTEMTIME::default();
        GetLocalTime(&mut t);
        format!(
            "{:04}{:02}{:02}_{:02}{:02}{:02}_{:03}",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
        )
    }
}

/// 把若干帧写成临时 PNG，并以 CF_DIB + PNG + CF_HDROP 一次写入剪贴板。
pub fn set_images(frames: &[Frame]) -> PResult<()> {
    if frames.is_empty() {
        return Err(err("没有可复制的图像"));
    }
    let dir = clip_dir();
    fs::create_dir_all(&dir).map_err(|e| err(format!("创建临时目录失败：{e}")))?;
    let stamp = clip_stamp();
    let pid = std::process::id();
    let mut paths = Vec::with_capacity(frames.len());
    for (i, frame) in frames.iter().enumerate() {
        let name = if frames.len() == 1 {
            format!("KYX_{stamp}_{pid}.png")
        } else {
            format!("KYX_{stamp}_{pid}_{:02}.png", i + 1)
        };
        let path = dir.join(name);
        let png = encode_png(frame).map_err(err)?;
        fs::write(&path, png).map_err(|e| err(format!("写临时 PNG 失败：{e}")))?;
        paths.push(path);
    }
    let dib = pack_dib(&frames[0]);
    let png = encode_png(&frames[0]).map_err(err)?;
    let drop = pack_dropfiles(&paths);
    match set_clipboard(&dib, &png, &drop) {
        Ok(()) => {
            cleanup_clip(&paths);
            Ok(())
        }
        Err(e) => {
            for path in &paths {
                let _ = fs::remove_file(path);
            }
            Err(err(e))
        }
    }
}

/// 退出时只删本进程写过的临时 PNG，不扫别人的文件。
pub fn cleanup_own_clip() {
    cleanup_clip(&[]);
}

pub(crate) fn pack_dropfiles(paths: &[PathBuf]) -> Vec<u8> {
    let header_size = std::mem::size_of::<DropFiles>();
    let mut wide: Vec<u16> = Vec::new();
    for p in paths {
        let abs = if p.is_absolute() {
            p.clone()
        } else {
            std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")).join(p)
        };
        wide.extend(abs.as_os_str().encode_wide());
        wide.push(0);
    }
    wide.push(0);
    let bytes = wide.len() * 2;
    let mut buf = vec![0u8; header_size + bytes];
    let hdr = DropFiles {
        p_files: header_size as u32,
        x: 0,
        y: 0,
        nc: 0,
        wide: 1,
    };
    unsafe {
        std::ptr::copy_nonoverlapping(
            (&hdr as *const DropFiles).cast::<u8>(),
            buf.as_mut_ptr(),
            header_size,
        );
        std::ptr::copy_nonoverlapping(
            wide.as_ptr().cast::<u8>(),
            buf.as_mut_ptr().add(header_size),
            bytes,
        );
    }
    buf
}

pub(crate) fn pack_dib(frame: &Frame) -> Vec<u8> {
    let w = frame.w as i32;
    let h = frame.h as i32;
    let pixel_bytes = frame.w * frame.h * 4;
    let mut buf = vec![0u8; 40 + pixel_bytes];
    buf[0..4].copy_from_slice(&40u32.to_le_bytes());
    buf[4..8].copy_from_slice(&w.to_le_bytes());
    buf[8..12].copy_from_slice(&(-h).to_le_bytes());
    buf[12..14].copy_from_slice(&1u16.to_le_bytes());
    buf[14..16].copy_from_slice(&32u16.to_le_bytes());
    buf[20..24].copy_from_slice(&(pixel_bytes as u32).to_le_bytes());
    let mut o = 40;
    for px in frame.rgb.chunks_exact(3) {
        buf[o] = px[2];
        buf[o + 1] = px[1];
        buf[o + 2] = px[0];
        buf[o + 3] = 255;
        o += 4;
    }
    buf
}

fn is_own_clip_filename(name: &str, pid: &str) -> bool {
    if !name.to_ascii_lowercase().ends_with(".png") {
        return false;
    }
    let stem = &name[..name.len() - 4];
    let parts: Vec<_> = stem.split('_').collect();
    let (date, time, millis, owner, segment) = match parts.as_slice() {
        ["KYX", date, time, millis, owner] => (*date, *time, *millis, *owner, None),
        ["KYX", date, time, millis, owner, segment] => {
            (*date, *time, *millis, *owner, Some(*segment))
        }
        _ => return false,
    };
    let digits = |s: &str, len: usize| s.len() == len && s.bytes().all(|b| b.is_ascii_digit());
    digits(date, 8)
        && digits(time, 6)
        && digits(millis, 3)
        && owner == pid
        && segment.map_or(true, |s| s.len() >= 2 && s.bytes().all(|b| b.is_ascii_digit()))
}

fn cleanup_clip(keep: &[PathBuf]) {
    let pid = std::process::id().to_string();
    let Ok(entries) = fs::read_dir(clip_dir()) else { return };
    for ent in entries.flatten() {
        let path = ent.path();
        if keep.iter().any(|k| k == &path) {
            continue;
        }
        let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if !is_own_clip_filename(name, &pid) {
            continue;
        }
        let _ = fs::remove_file(path);
    }
}

fn set_clipboard(dib: &[u8], png: &[u8], drop: &[u8]) -> Result<(), String> {
    unsafe {
        let mut opened = false;
        for _ in 0..8 {
            if OpenClipboard(std::ptr::null_mut()) != 0 {
                opened = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        if !opened {
            return Err("打不开剪贴板".into());
        }
        let result = write_formats(dib, png, drop);
        CloseClipboard();
        result
    }
}

unsafe fn write_formats(dib: &[u8], png: &[u8], drop: &[u8]) -> Result<(), String> {
    if EmptyClipboard() == 0 {
        return Err("清空剪贴板失败".into());
    }
    let h_dib = global_from(dib)?;
    if SetClipboardData(CF_DIB, h_dib).is_null() {
        GlobalFree(h_dib);
        return Err("写入位图失败".into());
    }
    let png_fmt = RegisterClipboardFormatW(wide("PNG").as_ptr());
    if png_fmt != 0 {
        let h_png = global_from(png)?;
        if SetClipboardData(png_fmt, h_png).is_null() {
            GlobalFree(h_png);
        }
    }
    let h_drop = global_from(drop)?;
    if SetClipboardData(CF_HDROP, h_drop).is_null() {
        GlobalFree(h_drop);
        return Err("写入文件格式失败".into());
    }
    Ok(())
}

fn global_from(bytes: &[u8]) -> Result<*mut core::ffi::c_void, String> {
    unsafe {
        let handle = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
        if handle.is_null() {
            return Err("分配剪贴板内存失败".into());
        }
        let ptr = GlobalLock(handle);
        if ptr.is_null() {
            GlobalFree(handle);
            return Err("锁定剪贴板内存失败".into());
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr.cast::<u8>(), bytes.len());
        GlobalUnlock(handle);
        Ok(handle)
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[repr(C)]
struct DropFiles {
    p_files: u32,
    x: i32,
    y: i32,
    nc: i32,
    wide: i32,
}

#[repr(C)]
#[derive(Default)]
#[allow(non_snake_case)]
struct SYSTEMTIME {
    wYear: u16,
    wMonth: u16,
    wDayOfWeek: u16,
    wDay: u16,
    wHour: u16,
    wMinute: u16,
    wSecond: u16,
    wMilliseconds: u16,
}

const GMEM_MOVEABLE: u32 = 0x0002;
const CF_DIB: u32 = 8;
const CF_HDROP: u32 = 15;

#[link(name = "user32")]
extern "system" {
    fn OpenClipboard(h: *mut core::ffi::c_void) -> i32;
    fn CloseClipboard() -> i32;
    fn EmptyClipboard() -> i32;
    fn SetClipboardData(format: u32, mem: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
    fn RegisterClipboardFormatW(name: *const u16) -> u32;
}

#[link(name = "kernel32")]
extern "system" {
    fn GlobalAlloc(flags: u32, bytes: usize) -> *mut core::ffi::c_void;
    fn GlobalLock(h: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
    fn GlobalUnlock(h: *mut core::ffi::c_void) -> i32;
    fn GlobalFree(h: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
    fn GetLocalTime(lp: *mut SYSTEMTIME);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::stitch::Frame;

    #[test]
    fn cleanup_matches_only_its_exact_pid_in_generated_filenames() {
        let pid = "1234";
        assert!(is_own_clip_filename("KYX_20261107_130001_123_1234.png", pid));
        assert!(is_own_clip_filename("KYX_20261107_130001_123_1234_01.PNG", pid));
        assert!(!is_own_clip_filename("KYX_20261107_130001_123_12340.png", pid));
        assert!(!is_own_clip_filename("KYX_20261107_123456_123_9876.png", pid));
        assert!(!is_own_clip_filename("KYX_20261107_130001_123_9876_1234.png", pid));
        assert!(!is_own_clip_filename("private_1234.png", pid));
    }

    #[test]
    fn dropfiles_contains_absolute_path_and_double_null() {
        let path = PathBuf::from(r"C:\Temp\KYX\a.png");
        let buf = pack_dropfiles(&[path]);
        assert!(buf.len() > 20);
        assert_eq!(u32::from_le_bytes(buf[0..4].try_into().unwrap()), 20);
        assert_eq!(i32::from_le_bytes(buf[16..20].try_into().unwrap()), 1);
        let wide: Vec<u16> = buf[20..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let text = String::from_utf16_lossy(&wide);
        assert!(text.contains(r"C:\Temp\KYX\a.png"));
        assert!(wide.ends_with(&[0, 0]));
    }

    #[test]
    fn dib_header_is_32bpp_top_down() {
        let frame = Frame::from_rgb(2, 1, vec![255, 0, 0, 0, 255, 0]).unwrap();
        let dib = pack_dib(&frame);
        assert_eq!(&dib[0..4], &40u32.to_le_bytes());
        assert_eq!(&dib[4..8], &2i32.to_le_bytes());
        assert_eq!(&dib[8..12], &(-1i32).to_le_bytes());
        assert_eq!(&dib[14..16], &32u16.to_le_bytes());
        assert_eq!(&dib[40..44], &[0, 0, 255, 255]);
        assert_eq!(&dib[44..48], &[0, 255, 0, 255]);
    }

    #[test]
    fn png_roundtrip_keeps_size() {
        let frame = Frame::from_rgb(3, 2, vec![
            255, 0, 0, 0, 255, 0, 0, 0, 255,
            10, 20, 30, 40, 50, 60, 70, 80, 90,
        ]).unwrap();
        let png = encode_png(&frame).unwrap();
        let img = image::load_from_memory(&png).unwrap().to_rgb8();
        assert_eq!(img.dimensions(), (3, 2));
        assert_eq!(img.get_pixel(0, 0).0, [255, 0, 0]);
    }

    #[test]
    fn stamp_looks_like_local_datetime() {
        let s = local_stamp();
        assert_eq!(s.len(), 15);
        assert_eq!(&s[8..9], "_");
        assert!(s.chars().all(|c| c.is_ascii_digit() || c == '_'));
    }

    #[test]
    #[ignore]
    fn live_copy_writes_temp_png() {
        let frame = Frame::from_rgb(12, 8, vec![200, 10, 10].repeat(12 * 8)).unwrap();
        set_images(&[frame]).unwrap();
        let found = std::fs::read_dir(clip_dir()).unwrap().filter_map(|e| e.ok()).any(|e| {
            e.path().extension().and_then(|x| x.to_str()) == Some("png")
        });
        assert!(found, "复制后临时目录应有 PNG");
    }

    #[test]
    #[ignore]
    fn live_clipboard_formats_and_file_lifecycle() {
        let pid = std::process::id();
        let marker = format!("_{pid}");
        let list = || -> Vec<PathBuf> {
            let Ok(rd) = fs::read_dir(clip_dir()) else { return vec![] };
            rd.filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| {
                    let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
                    name.contains(&marker) && name.to_ascii_lowercase().ends_with(".png")
                })
                .collect()
        };

        let red = Frame::from_rgb(16, 10, vec![200, 10, 10].repeat(16 * 10)).unwrap();
        set_images(&[red]).unwrap();
        let first = list();
        assert_eq!(first.len(), 1, "第一次复制应留下 1 个本进程文件：{first:?}");
        assert!(first[0].exists());

        std::thread::sleep(Duration::from_millis(30));
        let green = Frame::from_rgb(16, 10, vec![10, 200, 10].repeat(16 * 10)).unwrap();
        set_images(&[green]).unwrap();
        let second = list();
        assert_eq!(second.len(), 1, "第二次复制应替换而不是堆文件：{second:?}");
        assert_ne!(first[0], second[0]);
        assert!(!first[0].exists(), "下一轮复制后旧的本进程文件应被清掉");
        assert!(second[0].exists());

        cleanup_own_clip();
        let after = list();
        assert!(after.is_empty(), "退出清理应只清本进程文件：{after:?}");
        assert!(!second[0].exists());
    }
}
