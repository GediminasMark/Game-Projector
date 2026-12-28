//! What the output shows without a game: a window of ours over that monitor's desktop, black or with
//! the owner's picture or animation (`video`). It lies under the projector's window, which hides itself while it has
//! nothing to show (`Shared::cover`). A picture is drawn once with GDI and an animation stands still
//! under the projector's window, so neither costs anything while a game runs.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLACK_BRUSH, BeginPaint, DIB_RGB_COLORS, EndPaint, FillRect, GetStockObject, HBRUSH,
    InvalidateRect, PAINTSTRUCT, SetDIBitsToDevice, UpdateWindow,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

use crate::picture;
use crate::projector::{self, OUTPUT_CLASS};
use crate::shared::Monitor;
use crate::sys;
use crate::video::{self, Video};

struct Picture {
    pixels: Vec<u8>,
    width: i32,
    height: i32,
}

thread_local! {
    /// The window's thread has the picture; without one it's black.
    static PICTURE: RefCell<Option<Picture>> = const { RefCell::new(None) };
    /// Or the animation, if the file is one.
    static VIDEO: RefCell<Option<Video>> = const { RefCell::new(None) };
}

/// Keeps the window on top.
const RAISE: usize = 1;
/// Stops the animation while the projector's window is over it.
const PLAY: usize = 2;

/// The window; removed on drop.
pub struct Cover {
    hwnd: usize,
    failed: Arc<AtomicBool>,
}

impl Cover {
    /// The file couldn't be shown (it's black instead).
    pub fn failed(&self) -> bool {
        self.failed.load(Ordering::Relaxed)
    }
}

impl Drop for Cover {
    fn drop(&mut self) {
        unsafe {
            // Posted: the window's thread may still be reading a big file, and the UI mustn't wait for it.
            let _ = PostMessageW(Some(sys::hwnd(self.hwnd)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn spawn(monitor: &Monitor, picture: Option<PathBuf>) -> Option<Cover> {
    let (left, top, width, height) = (monitor.left, monitor.top, monitor.width, monitor.height);
    let failed = Arc::new(AtomicBool::new(false));
    let bad = failed.clone();
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("cover".into())
        .spawn(move || unsafe {
            let class = w!("GameProjectorCover");
            let Ok(hwnd) = projector::cover_monitor(class, w!("Game Projector cover"), wndproc, (left, top, width, height)) else {
                let _ = tx.send(None);
                return;
            };
            raise(hwnd);
            SetTimer(Some(hwnd), RAISE, 1000, None);
            let _ = tx.send(Some(hwnd.0 as usize));
            // Black until the file is read.
            let _ = UpdateWindow(hwnd);
            if let Some(path) = picture {
                if let Some(p) = load(&path, width, height) {
                    PICTURE.set(Some(p));
                    let _ = InvalidateRect(Some(hwnd), None, false);
                } else if let Ok(v) = Video::open(&path, hwnd, (width as u32, height as u32), bad.clone()) {
                    VIDEO.set(Some(v));
                    SetTimer(Some(hwnd), PLAY, 200, None);
                } else {
                    bad.store(true, Ordering::Relaxed);
                }
            }
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        })
        .ok()?;
    rx.recv().ok().flatten().map(|hwnd| Cover { hwnd, failed })
}

fn load(path: &Path, width: i32, height: i32) -> Option<Picture> {
    let pixels = picture::load(path, width.try_into().ok()?, height.try_into().ok()?)?;
    Some(Picture { pixels, width, height })
}

/// The projector's window while it shows something.
fn output() -> Option<HWND> {
    unsafe { FindWindowW(OUTPUT_CLASS, None).ok().filter(|&o| IsWindowVisible(o).as_bool()) }
}

/// Over other topmost windows (taskbar replacements), but right under the projector's.
fn raise(h: HWND) {
    unsafe {
        let above = output().unwrap_or(HWND_TOPMOST);
        let _ = SetWindowPos(h, Some(above), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

fn paint(h: HWND) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(h, &mut ps);
        PICTURE.with_borrow(|p| match p {
            Some(p) => {
                let info = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: p.width,
                        // Negative: top row first.
                        biHeight: -p.height,
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let (w, h) = (p.width as u32, p.height as u32);
                SetDIBitsToDevice(dc, 0, 0, w, h, 0, 0, 0, h, p.pixels.as_ptr().cast(), &info, DIB_RGB_COLORS);
            }
            // Over an animation GDI has nothing to draw.
            None if VIDEO.with_borrow(Option::is_some) => {}
            None => {
                let mut all = RECT::default();
                let _ = GetClientRect(h, &mut all);
                FillRect(dc, &all, HBRUSH(GetStockObject(BLACK_BRUSH).0));
            }
        });
        let _ = EndPaint(h, &ps);
    }
}

unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_PAINT => {
                paint(h);
                LRESULT(0)
            }
            WM_TIMER if wp.0 == PLAY => {
                VIDEO.with_borrow_mut(|v| {
                    if let Some(v) = v {
                        v.play(output().is_none());
                    }
                });
                LRESULT(0)
            }
            WM_TIMER => {
                raise(h);
                LRESULT(0)
            }
            video::WM_FRAME => {
                VIDEO.with_borrow(|v| {
                    if let Some(v) = v {
                        v.show();
                    }
                });
                LRESULT(0)
            }
            WM_CLOSE => {
                // The player goes before the window it draws into.
                drop(VIDEO.take());
                let _ = DestroyWindow(h);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            // No focus, no cursor: like the projector's window.
            _ => projector::wndproc(h, msg, wp, lp),
        }
    }
}
