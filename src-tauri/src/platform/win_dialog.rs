//! Windows 原生文件夹选择与资源管理器打开。

use std::path::{Path, PathBuf};

use windows::core::{HSTRING, PWSTR};
use windows::Win32::Foundation::{ERROR_CANCELLED, HWND, S_FALSE, S_OK};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::{
    FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName,
    FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
};

struct ComGuard(bool);
impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize(); }
        }
    }
}

fn pwstr_to_string(ptr: PWSTR) -> String {
    if ptr.is_null() {
        return String::new();
    }
    unsafe {
        let mut len = 0usize;
        while *ptr.0.add(len) != 0 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(ptr.0, len))
    }
}

/// 弹出系统选择文件夹窗口。在独立 STA 线程运行，传入父窗口句柄作为原生模态子窗口。
pub fn pick_folder(initial: Option<&Path>, owner_hwnd: Option<isize>) -> Result<Option<PathBuf>, String> {
    let initial = initial.map(|p| p.to_path_buf());
    std::thread::spawn(move || pick_folder_sta(initial.as_deref(), owner_hwnd))
        .join()
        .map_err(|_| "选择文件夹线程异常退出".to_string())?
}

fn pick_folder_sta(initial: Option<&Path>, owner_hwnd: Option<isize>) -> Result<Option<PathBuf>, String> {
    unsafe {
        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let should_uninit = hr == S_OK || hr == S_FALSE;
        if hr.is_err() && !should_uninit {
            return Err(format!("初始化系统窗口环境失败：{hr:?}"));
        }
        let _guard = ComGuard(should_uninit);

        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| format!("无法打开文件夹选择器：{e}"))?;

        let opts = dialog.GetOptions().unwrap_or_default();
        dialog
            .SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR)
            .map_err(|e| format!("配置文件夹选择器失败：{e}"))?;

        let title = HSTRING::from("选择图片保存文件夹");
        let _ = dialog.SetTitle(&title);

        if let Some(dir) = initial.filter(|p| p.is_dir()) {
            let wide = HSTRING::from(dir.as_os_str());
            if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&wide, None) {
                let _ = dialog.SetFolder(&item);
            }
        }

        let parent = HWND(owner_hwnd.unwrap_or(0) as *mut core::ffi::c_void);
        match dialog.Show(parent) {
            Ok(()) => {}
            Err(e) if e.code() == ERROR_CANCELLED.into() => return Ok(None),
            Err(e) => return Err(format!("打开文件夹选择器失败：{e}")),
        }

        let item = dialog
            .GetResult()
            .map_err(|e| format!("读取所选文件夹失败：{e}"))?;
        let raw = item
            .GetDisplayName(SIGDN_FILESYSPATH)
            .map_err(|e| format!("读取文件夹路径失败：{e}"))?;
        let text = pwstr_to_string(raw);
        CoTaskMemFree(Some(raw.0 as *const _));
        let trimmed = text.trim();
        if trimmed.is_empty() {
            Ok(None)
        } else {
            Ok(Some(PathBuf::from(trimmed)))
        }
    }
}

/// 去掉 Windows canonicalize 加上的 `\\?\` 前缀，explorer 不认这个前缀。
pub fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

pub fn open_folder(dir: &Path) -> Result<(), String> {
    let target = std::fs::canonicalize(dir)
        .map(|p| strip_verbatim_prefix(&p))
        .unwrap_or_else(|_| strip_verbatim_prefix(dir));
    if !target.is_dir() {
        return Err(format!("找不到文件夹「{}」", target.display()));
    }
    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteW(
            hwnd: *mut core::ffi::c_void,
            lpoperation: *const u16,
            lpfile: *const u16,
            lpparameters: *const u16,
            lpdirectory: *const u16,
            nshowcmd: i32,
        ) -> isize;
    }
    let verb = HSTRING::from("open");
    let file = HSTRING::from(target.as_os_str());
    let ret = unsafe {
        ShellExecuteW(
            core::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            core::ptr::null(),
            core::ptr::null(),
            1, // SW_SHOWNORMAL
        )
    };
    if ret <= 32 {
        return Err(format!("打开文件夹失败（系统错误码 {ret}）"));
    }
    Ok(())
}
