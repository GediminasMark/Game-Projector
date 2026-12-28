//! Tray icon on its own thread with its own hidden window: click shows the control window, the
//! menu shows it or quits; the tooltip shows the fps. The control window hides itself to the tray
//! when minimised (see `ui`).

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, OnceLock, mpsc};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

use crate::projector::Shared;
use crate::sys;

const CALLBACK: u32 = WM_APP + 1;
const MENU_SHOW: usize = 1;
const MENU_EXIT: usize = 2;

static SHARED: OnceLock<Arc<Shared>> = OnceLock::new();
/// Explorer broadcasts this after it restarts: the icon has to be added again.
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

/// The tray icon; removed on drop.
pub struct Tray {
    hwnd: usize,
}

impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            // Synchronous: the icon is gone before we return (no ghost icon after exit).
            SendMessageW(sys::hwnd(self.hwnd), WM_CLOSE, None, None);
        }
    }
}

pub fn spawn(shared: Arc<Shared>) -> Option<Tray> {
    let _ = SHARED.set(shared);
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("tray".into())
        .spawn(move || unsafe {
            let Some(hwnd) = create_window() else {
                let _ = tx.send(None);
                return;
            };
            notify(hwnd, NIM_ADD);
            SetTimer(Some(hwnd), 1, 1000, None);
            let _ = tx.send(Some(hwnd.0 as usize));
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        })
        .ok()?;
    rx.recv().ok().flatten().map(|hwnd| Tray { hwnd })
}

fn create_window() -> Option<HWND> {
    unsafe {
        let instance = GetModuleHandleW(None).ok()?;
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            lpszClassName: w!("GameProjectorTray"),
            ..Default::default()
        };
        RegisterClassExW(&class);
        TASKBAR_CREATED.store(RegisterWindowMessageW(w!("TaskbarCreated")), Ordering::Relaxed);
        // Never shown: it only receives the icon's messages.
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("GameProjectorTray"),
            w!("Game Projector tray"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .ok()?;
        // We run as administrator, the taskbar doesn't (nor do replacements such as Smooth): without
        // this Windows drops their "add your icon again" and possibly the clicks on the icon.
        for msg in [TASKBAR_CREATED.load(Ordering::Relaxed), CALLBACK] {
            let _ = ChangeWindowMessageFilterEx(hwnd, msg, MSGFLT_ALLOW, None);
        }
        Some(hwnd)
    }
}

fn tooltip() -> String {
    match SHARED.get() {
        Some(s) if s.running.load(Ordering::Relaxed) => format!("Game Projector · {} fps", s.fps.load(Ordering::Relaxed)),
        _ => "Game Projector · sustabdyta".into(),
    }
}

/// Our own icon from the exe (resource 1, see build.rs) in the tray's size; Windows' plain one without it.
fn icon() -> HICON {
    unsafe {
        let (w, h) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
        GetModuleHandleW(None)
            // Shared: Windows keeps one copy, so asking again every second loads nothing new.
            .and_then(|exe| LoadImageW(Some(exe.into()), PCWSTR(1 as _), IMAGE_ICON, w, h, LR_SHARED))
            .map(|i| HICON(i.0))
            .or_else(|_| LoadIconW(None, IDI_APPLICATION))
            .unwrap_or_default()
    }
}

fn notify(hwnd: HWND, action: windows::Win32::UI::Shell::NOTIFY_ICON_MESSAGE) {
    unsafe {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: CALLBACK,
            hIcon: icon(),
            ..Default::default()
        };
        let tip: Vec<u16> = tooltip().encode_utf16().take(data.szTip.len() - 1).collect();
        data.szTip[..tip.len()].copy_from_slice(&tip);
        let _ = Shell_NotifyIconW(action, &data);
    }
}

fn menu(hwnd: HWND) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(menu, MF_STRING, MENU_SHOW, w!("Rodyti"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, MENU_EXIT, w!("Išeiti"));
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        // Without this the menu doesn't close when clicking elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let _ = TrackPopupMenu(menu, TPM_RIGHTBUTTON, at.x, at.y, None, hwnd, None);
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
    }
}

unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            CALLBACK => {
                match lp.0 as u32 & 0xFFFF {
                    WM_LBUTTONUP | WM_LBUTTONDBLCLK => sys::show_main_window(),
                    WM_RBUTTONUP | WM_CONTEXTMENU => menu(h),
                    _ => {}
                }
                LRESULT(0)
            }
            WM_COMMAND => {
                match wp.0 & 0xFFFF {
                    MENU_SHOW => sys::show_main_window(),
                    MENU_EXIT => sys::close_main_window(),
                    _ => {}
                }
                LRESULT(0)
            }
            WM_TIMER => {
                notify(h, NIM_MODIFY);
                LRESULT(0)
            }
            WM_CLOSE => {
                notify(h, NIM_DELETE);
                let _ = DestroyWindow(h);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            m if m != 0 && m == TASKBAR_CREATED.load(Ordering::Relaxed) => {
                notify(h, NIM_ADD);
                LRESULT(0)
            }
            _ => DefWindowProcW(h, msg, wp, lp),
        }
    }
}
