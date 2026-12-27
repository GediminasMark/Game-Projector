//! The owner's in-game box: a small see-through window over the game's corner with the fps,
//! dropped frames and latency. It's an ordinary topmost window of ours: nothing is loaded into the
//! game (anti-cheat), clicks go through it and it never takes focus. It isn't hidden from capture
//! either: window capture of the game doesn't contain it, monitor capture does (see `App::opts`).
//! Can't show over a true exclusive-fullscreen game.

use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock, mpsc};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

use crate::config::Corner;
use crate::shared::Shared;
use crate::sys;

/// How often to refresh the text, follow the game and re-assert "topmost".
const TICK_MS: u32 = 500;
/// 0x00BBGGRR.
const BACKGROUND: COLORREF = COLORREF(0x0014_1414);
const TEXT: COLORREF = COLORREF(0x00F0_F0F0);
const TEXT_NO_FRAMES: COLORREF = COLORREF(0x0030_A0FF);
const OPACITY: u8 = 200;

static SHARED: OnceLock<Arc<Shared>> = OnceLock::new();

/// The box; removed on drop.
pub struct Hud {
    hwnd: usize,
}

impl Drop for Hud {
    fn drop(&mut self) {
        unsafe {
            SendMessageW(sys::hwnd(self.hwnd), WM_CLOSE, None, None);
        }
    }
}

pub fn spawn(shared: Arc<Shared>) -> Option<Hud> {
    let _ = SHARED.set(shared);
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("hud".into())
        .spawn(move || unsafe {
            let Some(hwnd) = create_window() else {
                let _ = tx.send(None);
                return;
            };
            SetTimer(Some(hwnd), 1, TICK_MS, None);
            let _ = tx.send(Some(hwnd.0 as usize));
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        })
        .ok()?;
    rx.recv().ok().flatten().map(|hwnd| Hud { hwnd })
}

fn create_window() -> Option<HWND> {
    unsafe {
        let instance = GetModuleHandleW(None).ok()?;
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            lpszClassName: w!("GameProjectorHud"),
            ..Default::default()
        };
        // Turned off and on: "already exists" is fine.
        RegisterClassExW(&class);
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("GameProjectorHud"),
            w!("Game Projector HUD"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .ok()?;
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), OPACITY, LWA_ALPHA);
        Some(hwnd)
    }
}

/// Put the box in the game's corner, or hide it when the game isn't being played.
fn tick(h: HWND) {
    let Some(shared) = SHARED.get() else { return };
    let game = shared.game.load(Ordering::Relaxed);
    unsafe {
        let playing = shared.running.load(Ordering::Relaxed) && game != 0 && GetForegroundWindow() == sys::hwnd(game);
        let Some(m) = playing.then(|| sys::game_monitor(game)).flatten() else {
            let _ = ShowWindow(h, SW_HIDE);
            return;
        };
        // Sized for the monitor: 26 px high on 1080p.
        let unit = m.height.max(720) / 40;
        let (width, height, gap) = (unit * 15, unit, unit / 2);
        let corner = shared.opts().hud_corner;
        let x = match corner {
            Corner::TopLeft | Corner::BottomLeft => m.left + gap,
            Corner::TopRight | Corner::BottomRight => m.left + m.width - width - gap,
        };
        let y = match corner {
            Corner::TopLeft | Corner::TopRight => m.top + gap,
            Corner::BottomLeft | Corner::BottomRight => m.top + m.height - height - gap,
        };
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), x, y, width, height, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        let _ = InvalidateRect(Some(h), None, false);
    }
}

fn paint(h: HWND) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(h, &mut ps);
        if let Some(shared) = SHARED.get() {
            let mut area = RECT::default();
            let _ = GetClientRect(h, &mut area);
            let brush = CreateSolidBrush(BACKGROUND);
            FillRect(dc, &area, brush);
            let _ = DeleteObject(brush.into());
            let font = CreateFontW(
                -(area.bottom * 6 / 10),
                0,
                0,
                0,
                FW_SEMIBOLD.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                w!("Segoe UI"),
            );
            let old = SelectObject(dc, font.into());
            SetBkMode(dc, TRANSPARENT);
            let no_frames = shared.fps.load(Ordering::Relaxed) == 0;
            SetTextColor(dc, if no_frames { TEXT_NO_FRAMES } else { TEXT });
            let mut text: Vec<u16> = shared.stats().encode_utf16().collect();
            DrawTextW(dc, &mut text, &mut area, DT_SINGLELINE | DT_CENTER | DT_VCENTER | DT_NOPREFIX);
            SelectObject(dc, old);
            let _ = DeleteObject(font.into());
        }
        let _ = EndPaint(h, &ps);
    }
}

unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_TIMER => {
                tick(h);
                LRESULT(0)
            }
            WM_PAINT => {
                paint(h);
                LRESULT(0)
            }
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_CLOSE => {
                let _ = DestroyWindow(h);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(h, msg, wp, lp),
        }
    }
}
