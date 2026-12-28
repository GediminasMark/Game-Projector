//! Win32 helpers: the windows you can capture, the monitors you can output to, process priority.

use windows::Wdk::Graphics::Direct3D::{
    D3DKMT_SCHEDULINGPRIORITYCLASS_HIGH, D3DKMT_SCHEDULINGPRIORITYCLASS_REALTIME, D3DKMTSetProcessSchedulingPriorityClass,
};
use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO, DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL,
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO,
    DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SDR_WHITE_LEVEL, DISPLAYCONFIG_SOURCE_DEVICE_NAME,
    DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplayMonitors, EnumDisplaySettingsW, GetMonitorInfoW, HDC, HMONITOR,
    MONITOR_DEFAULTTONEAREST, MONITORINFO, MONITORINFOEXW, MonitorFromWindow,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::{
    GetCurrentProcess, HIGH_PRIORITY_CLASS, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    SetPriorityClass,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowW, GWL_EXSTYLE, GetClientRect, GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, MONITORINFOF_PRIMARY, SW_HIDE, SW_RESTORE, SetForegroundWindow,
    ShowWindow, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, HSTRING, PCWSTR, PWSTR};

pub use crate::shared::{GameWindow, Monitor};

pub fn hwnd(h: usize) -> HWND {
    HWND(h as *mut core::ffi::c_void)
}

pub fn is_window_alive(h: usize) -> bool {
    unsafe { IsWindow(Some(hwnd(h))).as_bool() }
}

/// Whether a window is minimised (Windows draws no frames of it then).
pub fn is_minimized(h: usize) -> bool {
    unsafe { IsIconic(hwnd(h)).as_bool() }
}

fn exe_of(pid: u32) -> Option<String> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(process);
        if !ok {
            return None;
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        Some(path.rsplit('\\').next().unwrap_or(&path).to_string())
    }
}

unsafe extern "system" fn enum_window(h: HWND, lparam: LPARAM) -> BOOL {
    unsafe {
        let out = &mut *(lparam.0 as *mut Vec<GameWindow>);
        if !IsWindowVisible(h).as_bool() {
            return true.into();
        }
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        if ex & WS_EX_TOOLWINDOW.0 != 0 {
            return true.into();
        }
        // Windows on other virtual desktops, suspended UWP apps and the like.
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut _, size_of::<u32>() as u32);
        if cloaked != 0 {
            return true.into();
        }
        let len = GetWindowTextLengthW(h);
        if len <= 0 {
            return true.into();
        }
        let mut buf = vec![0u16; len as usize + 1];
        let n = GetWindowTextW(h, &mut buf);
        let title = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
        if title == "Program Manager" {
            return true.into();
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut pid));
        if pid == std::process::id() {
            return true.into();
        }
        let exe = exe_of(pid).unwrap_or_else(|| "?".into());
        out.push(GameWindow {
            hwnd: h.0 as usize,
            title,
            exe,
        });
        true.into()
    }
}

/// Visible top-level windows, `prefer_exe`'s first, then by title.
pub fn list_windows(prefer_exe: Option<&str>) -> Vec<GameWindow> {
    let mut out: Vec<GameWindow> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(enum_window), LPARAM(&mut out as *mut _ as isize));
    }
    out.sort_by_key(|w| (Some(w.exe.as_str()) != prefer_exe, w.title.to_lowercase()));
    out
}

fn monitor_info(m: HMONITOR) -> Option<Monitor> {
    unsafe {
        let mut mi = MONITORINFOEXW::default();
        mi.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if !GetMonitorInfoW(m, &mut mi.monitorInfo as *mut MONITORINFO).as_bool() {
            return None;
        }
        let r = mi.monitorInfo.rcMonitor;
        let end = mi.szDevice.iter().position(|&c| c == 0).unwrap_or(mi.szDevice.len());
        let mut mode = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        let hz = if EnumDisplaySettingsW(PCWSTR(mi.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode).as_bool() {
            mode.dmDisplayFrequency
        } else {
            0
        };
        Some(Monitor {
            device: String::from_utf16_lossy(&mi.szDevice[..end]),
            left: r.left,
            top: r.top,
            width: r.right - r.left,
            height: r.bottom - r.top,
            primary: mi.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
            hz,
        })
    }
}

unsafe extern "system" fn enum_monitor(m: HMONITOR, _: HDC, _: *mut RECT, lparam: LPARAM) -> BOOL {
    unsafe {
        let out = &mut *(lparam.0 as *mut Vec<Monitor>);
        if let Some(info) = monitor_info(m) {
            out.push(info);
        }
        true.into()
    }
}

/// Monitors, left to right.
pub fn list_monitors() -> Vec<Monitor> {
    let mut out: Vec<Monitor> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(enum_monitor), LPARAM(&mut out as *mut _ as isize));
    }
    out.sort_by_key(|m| (m.left, m.top));
    out
}

/// The device name of the monitor a window is (mostly) on.
pub fn monitor_of(h: usize) -> Option<String> {
    game_monitor(h).map(|m| m.device)
}

pub fn game_monitor(h: usize) -> Option<Monitor> {
    monitor_info(monitor_handle(h))
}

/// The monitor a window is (mostly) on.
pub fn monitor_handle(h: usize) -> HMONITOR {
    unsafe { MonitorFromWindow(hwnd(h), MONITOR_DEFAULTTONEAREST) }
}

fn rect_area(r: &RECT) -> i64 {
    (r.right - r.left).max(0) as i64 * (r.bottom - r.top).max(0) as i64
}

/// The main window of a running `exe` (the biggest visible one that isn't minimised).
pub fn find_window(exe: &str) -> Option<usize> {
    list_windows(None)
        .into_iter()
        .filter(|w| w.exe.eq_ignore_ascii_case(exe))
        .filter(|w| !is_minimized(w.hwnd))
        .max_by_key(|w| {
            let mut r = RECT::default();
            unsafe {
                let _ = GetWindowRect(hwnd(w.hwnd), &mut r);
            }
            rect_area(&r)
        })
        .map(|w| w.hwnd)
}

/// Whether a window covers its whole monitor (borderless or exclusive fullscreen).
pub fn covers_monitor(h: usize) -> bool {
    unsafe {
        let mut r = RECT::default();
        if GetWindowRect(hwnd(h), &mut r).is_err() {
            return false;
        }
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor_handle(h), &mut mi).as_bool() {
            return false;
        }
        let m = mi.rcMonitor;
        r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom
    }
}

/// The client area `(x, y, w, h)` inside what window capture delivers (the DWM frame bounds), in
/// pixels: drops the title bar and borders of windowed games.
pub fn client_area(h: usize) -> Option<(u32, u32, u32, u32)> {
    unsafe {
        let mut frame = RECT::default();
        DwmGetWindowAttribute(
            hwnd(h),
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut frame as *mut RECT as *mut _,
            size_of::<RECT>() as u32,
        )
        .ok()?;
        let mut client = RECT::default();
        GetClientRect(hwnd(h), &mut client).ok()?;
        let mut origin = POINT::default();
        if !ClientToScreen(hwnd(h), &mut origin).as_bool() {
            return None;
        }
        let x = (origin.x - frame.left).max(0) as u32;
        let y = (origin.y - frame.top).max(0) as u32;
        let (w, h) = (client.right.max(0) as u32, client.bottom.max(0) as u32);
        (w > 0 && h > 0).then_some((x, y, w, h))
    }
}

/// When HDR is on for `device` (e.g. `\\.\DISPLAY1`): the SDR white level in scRGB units
/// (1.0 = 80 nits), so the shader can map SDR white back to 1.0. `None` when HDR is off.
pub fn hdr_white(device: &str) -> Option<f32> {
    unsafe {
        let (mut np, mut nm) = (0u32, 0u32);
        GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm).ok().ok()?;
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut np,
            paths.as_mut_ptr(),
            &mut nm,
            modes.as_mut_ptr(),
            None,
        )
        .ok()
        .ok()?;
        for path in &paths[..np as usize] {
            let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                    size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                    adapterId: path.sourceInfo.adapterId,
                    id: path.sourceInfo.id,
                },
                ..Default::default()
            };
            if DisplayConfigGetDeviceInfo(&mut source.header) != 0 {
                continue;
            }
            let end = source.viewGdiDeviceName.iter().position(|&c| c == 0).unwrap_or(32);
            if String::from_utf16_lossy(&source.viewGdiDeviceName[..end]) != device {
                continue;
            }
            let target = |t| DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: t,
                size: 0,
                adapterId: path.targetInfo.adapterId,
                id: path.targetInfo.id,
            };
            let mut color = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    size: size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>() as u32,
                    ..target(DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO)
                },
                ..Default::default()
            };
            // Bit 1: advancedColorEnabled (HDR on).
            if DisplayConfigGetDeviceInfo(&mut color.header) != 0 || color.Anonymous.value & 2 == 0 {
                return None;
            }
            let mut white = DISPLAYCONFIG_SDR_WHITE_LEVEL {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    size: size_of::<DISPLAYCONFIG_SDR_WHITE_LEVEL>() as u32,
                    ..target(DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL)
                },
                SDRWhiteLevel: 1000,
            };
            let _ = DisplayConfigGetDeviceInfo(&mut white.header);
            return Some((white.SDRWhiteLevel.max(1000) as f32) / 1000.0);
        }
        None
    }
}

/// Now on the clock capture frames are stamped with (QPC), in 100 ns units.
pub fn now_100ns() -> i64 {
    unsafe {
        let (mut t, mut f) = (0i64, 0i64);
        let _ = QueryPerformanceCounter(&mut t);
        let _ = QueryPerformanceFrequency(&mut f);
        (t as i128 * 10_000_000 / f.max(1) as i128) as i64
    }
}

/// Our control window (eframe's), found by its title.
fn main_window() -> Option<HWND> {
    let h = unsafe { FindWindowW(PCWSTR::null(), &HSTRING::from(crate::ui::TITLE)).ok()? };
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    (pid == std::process::id()).then_some(h)
}

/// Ask for a picture file (blocks until the owner chooses; not for the control window's thread).
pub fn pick_picture() -> Option<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
    use windows::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_HIDEREADONLY, OFN_NOCHANGEDIR, OPENFILENAMEW,
    };
    let filter = HSTRING::from("Paveikslėliai ir vaizdo įrašai\0*.png;*.jpg;*.jpeg;*.webp;*.bmp;*.mp4;*.m4v;*.mov;*.wmv\0\0");
    let mut file = [0u16; 2048];
    unsafe {
        // The dialog shows shell folders, which need COM.
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let mut ask = OPENFILENAMEW {
            lStructSize: size_of::<OPENFILENAMEW>() as u32,
            hwndOwner: main_window().unwrap_or_default(),
            lpstrFilter: PCWSTR(filter.as_ptr()),
            lpstrFile: PWSTR(file.as_mut_ptr()),
            nMaxFile: file.len() as u32,
            Flags: OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_HIDEREADONLY | OFN_NOCHANGEDIR,
            ..Default::default()
        };
        let chosen = GetOpenFileNameW(&mut ask).as_bool();
        if com {
            CoUninitialize();
        }
        if !chosen {
            return None;
        }
    }
    let end = file.iter().position(|&c| c == 0)?;
    Some(std::ffi::OsString::from_wide(&file[..end]).into())
}

/// Hide the control window (to the tray).
pub fn hide_main_window() {
    if let Some(h) = main_window() {
        unsafe {
            let _ = ShowWindow(h, SW_HIDE);
        }
    }
}

/// The control window is on screen (not hidden in the tray, not minimised).
pub fn main_window_visible() -> bool {
    main_window().is_some_and(|h| unsafe { IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() })
}

/// Bring the control window back from the tray.
pub fn show_main_window() {
    if let Some(h) = main_window() {
        unsafe {
            let _ = ShowWindow(h, SW_RESTORE);
            let _ = SetForegroundWindow(h);
        }
    }
}

/// Close the app (as if the control window's X was clicked).
pub fn close_main_window() {
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
    if let Some(h) = main_window() {
        unsafe {
            let _ = PostMessageW(Some(h), WM_CLOSE, Default::default(), Default::default());
        }
    }
}

const TASK: &str = "Game Projector";

fn schtasks(args: &[&str]) -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("schtasks")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Whether the app starts at logon (a scheduled task: a Run key can't start an admin app).
pub fn autostart_enabled() -> bool {
    schtasks(&["/Query", "/TN", TASK])
}

/// Start at logon, elevated, into the tray, with no time limit; or stop doing that.
pub fn set_autostart(on: bool) -> Result<(), String> {
    if !on {
        return if schtasks(&["/Delete", "/TN", TASK, "/F"]) {
            Ok(())
        } else {
            Err("Nepavyko išjungti paleidimo su Windows".into())
        };
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let user = format!(
        "{}\\{}",
        std::env::var("USERDOMAIN").unwrap_or_default(),
        std::env::var("USERNAME").unwrap_or_default()
    );
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>4</Priority>
  </Settings>
  <Actions Context="Author"><Exec><Command>{exe}</Command><Arguments>--tray</Arguments></Exec></Actions>
</Task>"#,
        user = esc(&user),
        exe = esc(&exe.to_string_lossy()),
    );
    // schtasks wants the XML file in UTF-16 with a BOM.
    let mut bytes = vec![0xFF, 0xFE];
    bytes.extend(xml.encode_utf16().flat_map(|u| u.to_le_bytes()));
    let file = std::env::temp_dir().join("game-projector-task.xml");
    std::fs::write(&file, bytes).map_err(|e| e.to_string())?;
    let ok = schtasks(&["/Create", "/TN", TASK, "/XML", &file.to_string_lossy(), "/F"]);
    let _ = std::fs::remove_file(&file);
    if ok {
        Ok(())
    } else {
        Err("Nepavyko įjungti paleidimo su Windows".into())
    }
}

/// High CPU priority and the highest GPU scheduling priority Windows grants us (realtime needs
/// administrator rights). Returns the GPU priority that took, if any.
pub fn boost_priority() -> Option<&'static str> {
    unsafe {
        let me = GetCurrentProcess();
        let _ = SetPriorityClass(me, HIGH_PRIORITY_CLASS);
        if D3DKMTSetProcessSchedulingPriorityClass(me, D3DKMT_SCHEDULINGPRIORITYCLASS_REALTIME).0 >= 0 {
            return Some("realtime");
        }
        if D3DKMTSetProcessSchedulingPriorityClass(me, D3DKMT_SCHEDULINGPRIORITYCLASS_HIGH).0 >= 0 {
            return Some("high");
        }
        None
    }
}

/// Open a link in the default browser. Only https: we run elevated, and the shell would start
/// anything else it's given (files, programs, other protocols).
pub fn open_url(url: &str) {
    if !url.starts_with("https://") {
        return;
    }
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, PCWSTR, w};
    let url = HSTRING::from(url);
    unsafe {
        ShellExecuteW(None, w!("open"), &url, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

fn dpapi(data: &[u8], encrypt: bool) -> Option<Vec<u8>> {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData};
    use windows::core::PCWSTR;
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        let r = if encrypt {
            CryptProtectData(&input, PCWSTR::null(), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        } else {
            CryptUnprotectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        };
        r.ok()?;
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData.cast())));
        Some(bytes)
    }
}

/// Encrypt for this Windows user (DPAPI).
pub fn protect(data: &[u8]) -> Option<Vec<u8>> {
    dpapi(data, true)
}

pub fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
    dpapi(data, false)
}
