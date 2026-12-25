//! Everything that talks to Windows: listing windows, closing processes, closing a browser tab,
//! reading app icons, writing the hosts file with elevation, and autostart.
//! Replaces the PowerShell scripts of the Electron version with direct Win32 calls.

#![allow(unsafe_code)]

use std::collections::HashMap;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use disturbless_core::hosts;
use disturbless_core::procs::{self, Proc};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, TRUE, WAIT_OBJECT_0};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
    GetObjectW, HGDIOBJ, ReleaseDC,
};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_NORMAL, GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::System::Threading::{
    GetExitCodeProcess, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
    VIRTUAL_KEY, VK_CONTROL,
};
use windows::Win32::UI::Shell::{
    SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON,
    SHGetFileInfoW, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, EnumWindows, FindWindowExW, GW_OWNER, GWL_EXSTYLE, GetClassNameW,
    GetForegroundWindow, GetIconInfo, GetWindow, GetWindowLongW, GetWindowTextLengthW,
    GetWindowTextW, GetWindowThreadProcessId, ICONINFO, IsWindowVisible, PostMessageW, SW_HIDE,
    SetForegroundWindow, WM_CLOSE, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, PCWSTR, PWSTR, w};

#[derive(Clone, Debug, serde::Serialize)]
pub struct WinInfo {
    /// The window handle.
    pub window: isize,
    pub pid: u32,
    pub name: String,
    pub title: String,
    pub path: String,
    /// The program shows nothing but an overlay.
    pub overlay: bool,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    OsString::from_wide(&buf[..end])
        .to_string_lossy()
        .into_owned()
}

/// Every running process, named without ".exe" (what PowerShell calls `ProcessName`).
fn processes() -> Vec<Proc> {
    let mut out = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let mut e = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut e).is_ok() {
            loop {
                let full = from_wide(&e.szExeFile);
                let name = full
                    .strip_suffix(".exe")
                    .or_else(|| full.strip_suffix(".EXE"))
                    .unwrap_or(&full)
                    .to_string();
                out.push(Proc {
                    pid: e.th32ProcessID,
                    parent: e.th32ParentProcessID,
                    name,
                });
                if Process32NextW(snap, &mut e).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    out
}

/// pid → process name.
fn process_names() -> HashMap<u32, String> {
    processes().into_iter().map(|p| (p.pid, p.name)).collect()
}

fn process_path(pid: u32) -> String {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        let ok =
            QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len)
                .is_ok();
        let _ = CloseHandle(h);
        if ok {
            String::from_utf16_lossy(&buf[..len as usize])
        } else {
            String::new()
        }
    }
}

fn title_of(hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; len as usize + 1];
        let n = GetWindowTextW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }
}

fn pid_of(hwnd: HWND) -> u32 {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

const STORE_FRAME: &str = "ApplicationFrameWindow";
const STORE_CONTENT: &str = "Windows.UI.Core.CoreWindow";

fn class_of(hwnd: HWND) -> String {
    let mut buf = [0u16; 64];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// The program a window belongs to. Store apps show themselves inside a window of ApplicationFrameHost, so ask the
/// content window for its owner. While the app is minimised, that one waits outside the frame, under the same title.
fn owner_of(hwnd: HWND) -> u32 {
    if class_of(hwnd) != STORE_FRAME {
        return pid_of(hwnd);
    }
    let (class, title) = (wide(STORE_CONTENT), title_of(hwnd));
    let class = PCWSTR(class.as_ptr());
    let content = unsafe {
        FindWindowExW(Some(hwnd), None, class, PCWSTR::null()).or_else(|none| {
            if title.is_empty() {
                return Err(none);
            }
            let title = wide(&title);
            FindWindowExW(None, None, class, PCWSTR(title.as_ptr()))
        })
    };
    pid_of(content.unwrap_or(hwnd))
}

/// Overlays and the like, often invisible: Windows keeps them off the taskbar.
fn is_overlay(hwnd: HWND) -> bool {
    let style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
    style & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) != 0 && style & WS_EX_APPWINDOW.0 == 0
}

unsafe extern "system" fn collect_main_windows(hwnd: HWND, lparam: LPARAM) -> BOOL {
    unsafe {
        let found = &mut *(lparam.0 as *mut Vec<(HWND, String)>);
        if !IsWindowVisible(hwnd).as_bool() {
            return TRUE;
        }
        if GetWindow(hwnd, GW_OWNER).is_ok_and(|h| !h.is_invalid()) {
            return TRUE; // owned windows (dialogs) are not a program's main window
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4);
        if cloaked != 0 {
            return TRUE; // hidden UWP shells and windows on other desktops
        }
        let title = title_of(hwnd);
        if title.is_empty() {
            return TRUE;
        }
        found.push((hwnd, title));
        TRUE
    }
}

/// One entry per process that has a visible main window with a title.
pub fn list_windows() -> Vec<WinInfo> {
    let mut found: Vec<(HWND, String)> = Vec::new();
    unsafe {
        let _ = EnumWindows(
            Some(collect_main_windows),
            LPARAM((&mut found as *mut Vec<(HWND, String)>) as isize),
        );
    }
    // an overlay only stands for a program that has no other window
    found.sort_by_cached_key(|(hwnd, _)| is_overlay(*hwnd));
    let names = process_names();
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for (hwnd, title) in found {
        let pid = owner_of(hwnd);
        if pid == 0 || !seen.insert(pid) {
            continue;
        }
        let path = process_path(pid);
        let name = names.get(&pid).cloned().unwrap_or_else(|| {
            PathBuf::from(&path)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default()
        });
        out.push(WinInfo {
            window: hwnd.0 as isize,
            pid,
            name,
            title,
            path,
            overlay: is_overlay(hwnd),
        });
    }
    out
}

/// The active window with its program and full title.
pub fn foreground() -> Option<WinInfo> {
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_invalid() {
        return None;
    }
    let pid = pid_of(hwnd);
    let path = process_path(pid);
    let name = process_names().remove(&pid).unwrap_or_default();
    Some(WinInfo {
        window: hwnd.0 as isize,
        pid,
        name,
        title: title_of(hwnd),
        path,
        overlay: is_overlay(hwnd),
    })
}

unsafe extern "system" fn post_close(hwnd: HWND, lparam: LPARAM) -> BOOL {
    unsafe {
        // the content of a minimised Store app is left out: closing its frame closes the app, and lets it ask first
        if owner_of(hwnd) == lparam.0 as u32 && class_of(hwnd) != STORE_CONTENT {
            let _ = PostMessageW(Some(hwnd), WM_CLOSE, Default::default(), Default::default());
        }
        TRUE
    }
}

/// Ask the program to close: WM_CLOSE to its windows, so it can still offer to save.
pub fn close_process(pid: u32) {
    if pid == 0 || pid == std::process::id() {
        return;
    }
    unsafe {
        let _ = EnumWindows(Some(post_close), LPARAM(pid as isize));
    }
}

/// End a program that did not close, with its helpers but not the other programs it started (`procs::to_end`).
pub fn end_process(pid: u32, blocked: &[String]) {
    for p in procs::to_end(pid, &processes(), std::process::id(), blocked) {
        unsafe {
            if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, p) {
                let _ = TerminateProcess(h, 1);
                let _ = CloseHandle(h);
            }
        }
    }
}

/// The title of `window` if that is the active one.
pub fn title_in_front(window: isize) -> Option<String> {
    let hwnd = unsafe { GetForegroundWindow() };
    (hwnd.0 as isize == window).then(|| title_of(hwnd))
}

/// Close the tab being viewed with Ctrl+W, but only if the active window is still that browser window with the
/// very same title (so a different tab is never closed by mistake).
pub fn close_active_tab(window: isize, title: &str) -> &'static str {
    if title_in_front(window).as_deref() != Some(title) {
        return "skipped";
    }
    let key = |vk: u16, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    KEYBD_EVENT_FLAGS(0)
                },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let ctrl = VK_CONTROL.0;
    let inputs = [
        key(ctrl, false),
        key(b'W' as u16, false),
        key(b'W' as u16, true),
        key(ctrl, true),
    ];
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    if sent == inputs.len() as u32 {
        "closed"
    } else {
        "error"
    }
}

// ───────────────────────── app list: readable name and real icon ─────────────────────────

fn file_description(path: &str) -> String {
    unsafe {
        let p = wide(path);
        let size = GetFileVersionInfoSizeW(PCWSTR(p.as_ptr()), None);
        if size == 0 {
            return String::new();
        }
        let mut buf = vec![0u8; size as usize];
        if GetFileVersionInfoW(PCWSTR(p.as_ptr()), None, size, buf.as_mut_ptr().cast()).is_err() {
            return String::new();
        }
        let mut ptr = std::ptr::null_mut();
        let mut len = 0u32;
        let mut lang_cp: Option<(u16, u16)> = None;
        if VerQueryValueW(
            buf.as_ptr().cast(),
            w!("\\VarFileInfo\\Translation"),
            &mut ptr,
            &mut len,
        )
        .as_bool()
            && len >= 4
        {
            let pair = ptr as *const u16;
            lang_cp = Some((*pair, *pair.add(1)));
        }
        let (lang, cp) = lang_cp.unwrap_or((0x0409, 0x04B0));
        let sub = wide(&format!(
            "\\StringFileInfo\\{lang:04x}{cp:04x}\\FileDescription"
        ));
        if VerQueryValueW(
            buf.as_ptr().cast(),
            PCWSTR(sub.as_ptr()),
            &mut ptr,
            &mut len,
        )
        .as_bool()
            && len > 0
        {
            let s = std::slice::from_raw_parts(ptr as *const u16, len as usize);
            return from_wide(s).trim().to_string();
        }
        String::new()
    }
}

fn encode_png(rgba: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut bytes, width, height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().ok()?;
        writer.write_image_data(rgba).ok()?;
    }
    Some(bytes)
}

fn icon_png_base64(path: &str) -> String {
    unsafe {
        let p = wide(path);
        let mut sfi = SHFILEINFOW::default();
        let r = SHGetFileInfoW(
            PCWSTR(p.as_ptr()),
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut sfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if r == 0 || sfi.hIcon.is_invalid() {
            return String::new();
        }
        let mut out = String::new();
        let mut info = ICONINFO::default();
        if GetIconInfo(sfi.hIcon, &mut info).is_ok() {
            if !info.hbmColor.is_invalid() {
                let mut bm = BITMAP::default();
                GetObjectW(
                    HGDIOBJ(info.hbmColor.0),
                    std::mem::size_of::<BITMAP>() as i32,
                    Some((&mut bm as *mut BITMAP).cast()),
                );
                let (width, height) = (bm.bmWidth.max(1), bm.bmHeight.max(1));
                let mut bi = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: width,
                        biHeight: -height, // top-down
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let mut px = vec![0u8; (width * height * 4) as usize];
                let dc = GetDC(None);
                let lines = GetDIBits(
                    dc,
                    info.hbmColor,
                    0,
                    height as u32,
                    Some(px.as_mut_ptr().cast()),
                    &mut bi,
                    DIB_RGB_COLORS,
                );
                ReleaseDC(None, dc);
                if lines != 0 {
                    let no_alpha = px.as_chunks::<4>().0.iter().all(|c| c[3] == 0);
                    for c in px.as_chunks_mut::<4>().0 {
                        c.swap(0, 2); // BGRA → RGBA
                        if no_alpha {
                            c[3] = 255;
                        }
                    }
                    if let Some(bytes) = encode_png(&px, width as u32, height as u32) {
                        out = base64::engine::general_purpose::STANDARD.encode(bytes);
                    }
                }
                let _ = DeleteObject(HGDIOBJ(info.hbmColor.0));
            }
            if !info.hbmMask.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(info.hbmMask.0));
            }
        }
        let _ = DestroyIcon(sfi.hIcon);
        out
    }
}

/// Bring a window to the front (allowed right after the user clicked one of our windows).
pub fn focus_window(window: isize) -> bool {
    unsafe { SetForegroundWindow(HWND(window as *mut _)).as_bool() }
}

/// A readable name for a program: its file description ("Microsoft Edge"), else its capitalised process name. Many
/// Store apps have no description, but then their name is in the title of their window, after that of an open file.
pub fn display_name(app: &WinInfo) -> String {
    let desc = if app.path.is_empty() {
        String::new()
    } else {
        file_description(&app.path)
    };
    if !desc.trim().is_empty() {
        return desc.trim().to_string();
    }
    let name = app.title.rsplit(" - ").next().unwrap_or_default().trim();
    if app.path.contains(r"\WindowsApps\") && !name.is_empty() {
        return name.to_string();
    }
    let mut c = app.name.chars();
    c.next().map_or_else(String::new, |f| {
        f.to_uppercase().collect::<String>() + c.as_str()
    })
}

#[derive(Clone, Debug)]
pub struct RichApp {
    pub info: WinInfo,
    pub label: String,
    pub icon: String,
}

/// Open apps (one per program name) with their readable name and icon.
pub fn list_apps_rich() -> Vec<RichApp> {
    let mut seen = std::collections::HashSet::new();
    list_windows()
        .into_iter()
        .filter(|w| seen.insert(w.name.to_lowercase()))
        .map(|w| RichApp {
            label: display_name(&w),
            icon: if w.path.is_empty() {
                String::new()
            } else {
                icon_png_base64(&w.path)
            },
            info: w,
        })
        .collect()
}

// ───────────────────────── hosts file ─────────────────────────

/// `C:\Windows\System32`, asked from Windows itself: an environment variable could point somewhere else.
fn system_dir() -> PathBuf {
    let mut buf = [0u16; 260];
    let n = unsafe { GetSystemDirectoryW(Some(&mut buf)) } as usize;
    if n == 0 || n > buf.len() {
        return PathBuf::from(r"C:\Windows\System32");
    }
    PathBuf::from(OsString::from_wide(&buf[..n]))
}

pub fn hosts_path() -> PathBuf {
    system_dir().join(r"drivers\etc\hosts")
}

/// The hosts file as text (empty when the machine has none). An error must never be taken for an empty file: writing
/// that back would wipe the user's own lines.
pub fn read_hosts() -> std::io::Result<String> {
    let mut tries = 0;
    loop {
        match std::fs::read(hosts_path()) {
            Ok(bytes) => return Ok(hosts::decode(&bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(String::new()),
            // a virus scanner or an editor may be holding it for a moment
            Err(_) if tries < 10 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            Err(e) => return Err(e),
        }
    }
}

/// Put `text` in `file`, ready for `copy_to_hosts`. The file is swapped in whole, so it can be replaced while Windows
/// is still asking for permission.
pub fn stage_hosts(file: &Path, text: &str) -> std::io::Result<()> {
    let new = file.with_extension("new");
    std::fs::write(&new, hosts::encode(text))?;
    std::fs::rename(&new, file)
}

/// Copy `file` over the hosts file through a hidden elevated `cmd`. Windows asks the user for permission, which can
/// take minutes; what counts is what `file` holds when they say yes. Everything that runs elevated is named by its
/// full path (and `/d` skips start-up commands from the registry), so no other program can take its place.
pub fn copy_to_hosts(file: &Path) -> Result<(), String> {
    let dir = system_dir();
    let params = format!(
        "/d /c copy /y \"{}\" \"{}\" >nul && \"{}\" /flushdns >nul",
        file.display(),
        hosts_path().display(),
        dir.join("ipconfig.exe").display()
    );
    run_elevated(&dir.join("cmd.exe"), &params, &dir, 120_000)
}

fn run_elevated(exe: &Path, params: &str, dir: &Path, timeout_ms: u32) -> Result<(), String> {
    unsafe {
        let (verb, args) = (wide("runas"), wide(params));
        let (file, dir) = (wide(&exe.to_string_lossy()), wide(&dir.to_string_lossy()));
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS,
            lpVerb: PCWSTR(verb.as_ptr()),
            lpFile: PCWSTR(file.as_ptr()),
            lpParameters: PCWSTR(args.as_ptr()),
            lpDirectory: PCWSTR(dir.as_ptr()),
            nShow: SW_HIDE.0,
            ..Default::default()
        };
        ShellExecuteExW(&mut info).map_err(|_| "uac-declined-or-failed".to_string())?;
        if info.hProcess.is_invalid() {
            return Err("uac-declined-or-failed".into());
        }
        let waited = WaitForSingleObject(info.hProcess, timeout_ms);
        let mut code = 1u32;
        let _ = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
        if waited == WAIT_OBJECT_0 && code == 0 {
            Ok(())
        } else {
            Err("uac-declined-or-failed".into())
        }
    }
}

// ───────────────────────── autostart ─────────────────────────

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// Add or remove this app from the user's startup list (current user only, no admin needed).
pub fn set_autostart(on: bool) -> Result<(), String> {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE};
    let run = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(RUN_KEY, KEY_SET_VALUE)
        .map_err(|e| e.to_string())?;
    if on {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        run.set_value("Disturbless", &format!("\"{}\" --hidden", exe.display()))
            .map_err(|e| e.to_string())
    } else {
        match run.delete_value("Disturbless") {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}
