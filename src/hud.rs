//! The owner's in-game box: over the game's corner, a header (live, viewers, who is in the chat,
//! fps, latency) and the last chat messages and events as cards that slide in and fade out.
//!
//! It's an ordinary topmost window of ours: nothing is loaded into the game (anti-cheat), clicks go
//! through it (except while the owner drags it to another place, `Shared::hud_edit`) and it never takes
//! focus. It isn't hidden from capture either: window capture of the
//! game doesn't contain it, monitor capture does (see `App::opts`). Can't show over a true
//! exclusive-fullscreen game.
//!
//! Direct2D draws into a small bitmap which becomes the window with per-pixel alpha
//! (`UpdateLayeredWindow`). It's redrawn only while something moves or changes.

use std::sync::atomic::Ordering;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::{
    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_METRICS, DWRITE_TEXT_RANGE, DWriteCreateFactory, IDWriteFactory, IDWriteTextLayout,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
    DeleteDC, DeleteObject, HBITMAP, HDC, HGDIOBJ, SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Result, w};
use windows_numerics::Vector2;

use crate::cards::Stack;
use crate::chat::{Feed, Line};
use crate::config::Corner;
use crate::layout;
use crate::shared::{Monitor, Shared};
use crate::sys;
use crate::twitch::{Phase, Twitch};

/// Sleep between looks: while something moves (~60 fps), while nothing does, while hidden.
const MOVING_MS: u32 = 15;
const STILL_MS: u32 = 100;
const HIDDEN_MS: u32 = 400;
/// How often to follow the game's monitor and re-assert "topmost".
const FOLLOW: Duration = Duration::from_millis(500);

/// Most chat cards at once, most names in the header.
const MAX_CARDS: usize = 5;
const MAX_NAMES: usize = 8;

/// Sizes in pixels on a 1080p monitor.
const WIDTH: f32 = 360.0;
const HEIGHT: f32 = 640.0;
const EDGE: f32 = 16.0;
const GAP: f32 = 6.0;
const PAD_X: f32 = 12.0;
const PAD_Y: f32 = 8.0;
const RADIUS: f32 = 10.0;
const SMALL: f32 = 12.5;
const NORMAL: f32 = 14.5;
/// Events are smaller than chat messages.
const EVENT_PAD_Y: f32 = 4.0;

fn pad_y(line: &Line) -> f32 {
    if line.event.is_some() { EVENT_PAD_Y } else { PAD_Y }
}

const PANEL: [u8; 3] = [0x12, 0x12, 0x18];
const WHITE: [u8; 3] = [0xF4, 0xF4, 0xF8];
const MUTED: [u8; 3] = [0xA8, 0xA8, 0xB8];
const LIVE: [u8; 3] = [0xFF, 0x46, 0x55];
const WARN: [u8; 3] = [0xFF, 0xA0, 0x30];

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

pub fn spawn(shared: Arc<Shared>, twitch: Arc<Twitch>) -> Option<Hud> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("hud".into())
        .spawn(move || match create_window() {
            Ok(hwnd) => {
                let _ = tx.send(Some(hwnd.0 as usize));
                run(hwnd, &shared, &twitch);
            }
            Err(_) => {
                let _ = tx.send(None);
            }
        })
        .ok()?;
    rx.recv().ok().flatten().map(|hwnd| Hud { hwnd })
}

fn create_window() -> Result<HWND> {
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            lpszClassName: w!("GameProjectorHud"),
            // Only seen while dragging: otherwise the mouse goes through.
            hCursor: LoadCursorW(None, IDC_SIZEALL).unwrap_or_default(),
            ..Default::default()
        };
        // Turned off and on: "already exists" is fine.
        RegisterClassExW(&class);
        CreateWindowExW(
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
    }
}

unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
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

/// Let the mouse through to the game, or take it so the box can be dragged.
fn take_mouse(h: HWND, take: bool) {
    unsafe {
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
        let through = WS_EX_TRANSPARENT.0 as isize;
        SetWindowLongPtrW(h, GWL_EXSTYLE, if take { ex & !through } else { ex | through });
    }
}

fn cursor() -> POINT {
    let mut at = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut at);
    }
    at
}

/// Runs until the window is closed.
fn run(h: HWND, shared: &Shared, twitch: &Twitch) {
    let mut painter: Option<Painter> = None;
    let mut at = POINT::default();
    let mut followed: Option<Instant> = None;
    let mut screen: Option<Monitor> = None;
    let mut spot = (Corner::default(), None);
    let mut editing = false;
    // Dragging: the cursor's place on the box, and where the box is until the settings have it.
    let mut grab: Option<POINT> = None;
    let mut dragged: Option<(Corner, [f32; 2])> = None;
    let mut header_height = 0;
    let mut opacity = 0.0f32;
    let mut header = Header::default();
    let mut last = Instant::now();
    let mut msg = MSG::default();
    let mut sleep = HIDDEN_MS;
    loop {
        let mut released = false;
        unsafe {
            let _ = MsgWaitForMultipleObjects(None, false, sleep, QS_ALLINPUT);
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    return;
                }
                if msg.message == WM_LBUTTONDOWN && editing {
                    // The header is what's dragged; the cards follow it.
                    let below = painter
                        .as_ref()
                        .filter(|_| !spot.0.is_top())
                        .map_or(0, |p| p.canvas.height - header_height);
                    let c = cursor();
                    grab = Some(POINT {
                        x: c.x - at.x,
                        y: c.y - at.y - below,
                    });
                    SetCapture(h);
                }
                released |= msg.message == WM_LBUTTONUP;
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        let now = Instant::now();
        let dt = now.duration_since(last).as_secs_f32().min(0.05);
        last = now;

        let game = shared.game.load(Ordering::Relaxed);
        if editing != shared.hud_edit.load(Ordering::Relaxed) {
            editing = !editing;
            take_mouse(h, editing);
            followed = None;
        }
        if let (Some(g), Some(m), Some(p)) = (grab, &screen, &painter) {
            let c = cursor();
            dragged = Some(layout::to_corner(
                (c.x - g.x - m.left, c.y - g.y - m.top),
                (p.canvas.width, header_height),
                (m.width, m.height),
            ));
            let held = !released && unsafe { GetCapture() } == h;
            if !held || !editing {
                grab = None;
                unsafe {
                    let _ = ReleaseCapture();
                }
                if let Ok(mut s) = shared.hud_spot.lock() {
                    *s = dragged;
                }
            }
        } else if dragged.is_some() && shared.hud_spot.lock().is_ok_and(|s| s.is_none()) {
            // The settings have it now.
            dragged = None;
        }

        let playing = shared.running.load(Ordering::Relaxed) && game != 0 && unsafe { GetForegroundWindow() } == sys::hwnd(game);
        if !playing && !editing {
            // Gone at once: it must not cover whatever the owner switched to.
            if opacity > 0.0 {
                unsafe {
                    let _ = ShowWindow(h, SW_HIDE);
                }
                opacity = 0.0;
            }
            followed = None;
            sleep = HIDDEN_MS;
            continue;
        }

        let opts = shared.opts();
        let mut changed = false;
        let wanted = match dragged {
            Some((corner, offset)) => (corner, Some(offset)),
            None => (opts.hud_corner, opts.hud_offset),
        };
        if spot != wanted || followed.is_none_or(|t| t.elapsed() >= FOLLOW) {
            changed |= spot.0 != wanted.0;
            spot = wanted;
            followed = Some(now);
            // Not while dragging: the box stays on the screen it's dragged on.
            if grab.is_none() {
                screen = if game != 0 {
                    sys::game_monitor(game)
                } else {
                    sys::list_monitors().into_iter().find(|m| m.primary)
                };
            }
            let Some(m) = &screen else { continue };
            let scale = (m.height as f32 / 1080.0).max(0.75);
            if painter.as_ref().is_none_or(|p| p.scale != scale) {
                painter = Painter::new(scale).ok();
                changed = true;
            }
            let Some(p) = &painter else { continue };
            let offset = match spot.1 {
                Some([x, y]) => ((x * m.width as f32).round() as i32, (y * m.height as f32).round() as i32),
                None => ((EDGE * scale) as i32, (EDGE * scale) as i32),
            };
            let (x, y) = layout::from_corner(spot.0, offset, (p.canvas.width, p.canvas.height), (m.width, m.height));
            let place = POINT {
                x: m.left + x,
                y: m.top + y,
            };
            changed |= place != at;
            at = place;
            unsafe {
                let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE);
            }
        }
        let Some(p) = painter.as_mut() else { continue };

        let corner = spot.0;
        let fresh = if editing {
            Header::drag_me()
        } else {
            Header::new(shared, twitch, opts.hud_people)
        };
        changed |= fresh != header;
        header = fresh;
        let lines = twitch.feed.recent(opts.chat_secs, MAX_CARDS);
        let moving = p.step(now, &lines, corner);
        if opacity < 1.0 {
            changed = true;
        }
        let first = opacity == 0.0;
        opacity = (opacity + dt / 0.18).min(1.0);
        if changed || moving || p.was_moving {
            // A lost render target: make a new one next time.
            match p.draw(&header, corner) {
                Ok(height) => header_height = height as i32,
                Err(_) => {
                    painter = None;
                    followed = None;
                    continue;
                }
            }
            p.show(h, at, opacity);
            if first {
                unsafe {
                    let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                }
            }
        }
        // One more frame after the last movement, so the resting picture is exact.
        p.was_moving = moving;
        sleep = if moving || opacity < 1.0 || grab.is_some() {
            MOVING_MS
        } else {
            STILL_MS
        };
    }
}

/// What the header says.
#[derive(Default, PartialEq)]
struct Header {
    /// Connected to Twitch: on air, viewers and chat.
    twitch: Option<(bool, String)>,
    people: String,
    fps: u32,
    stats: String,
}

impl Header {
    fn new(shared: &Shared, twitch: &Twitch, people: bool) -> Header {
        let connected = matches!(twitch.phase(), Phase::Live { .. });
        let fps = shared.fps.load(Ordering::Relaxed);
        let ms = shared.latency_us.load(Ordering::Relaxed) as f32 / 1000.0;
        Header::from(&twitch.feed, connected, people, fps, ms)
    }

    /// Shown while the box can be dragged.
    fn drag_me() -> Header {
        Header {
            twitch: Some((true, "Tempk mane pele".into())),
            people: "Baigęs programoje spausk „Palikti čia“".into(),
            fps: 1,
            stats: String::new(),
        }
    }

    fn from(feed: &Feed, connected: bool, people: bool, fps: u32, ms: f32) -> Header {
        Header {
            twitch: connected.then(|| (feed.is_live(), feed.summary())),
            people: if connected && people {
                feed.people(MAX_NAMES)
            } else {
                String::new()
            },
            fps,
            stats: format!("{fps} fps · {ms:.0} ms"),
        }
    }
}

/// A 32-bit bitmap to draw on and hand to the window.
struct Canvas {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    #[cfg_attr(not(test), allow(dead_code))]
    bits: *const u8,
    width: i32,
    height: i32,
}

impl Canvas {
    fn new(width: i32, height: i32) -> Result<Canvas> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // Negative: top row first.
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        unsafe {
            let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let dc = CreateCompatibleDC(None);
            let old = SelectObject(dc, bitmap.into());
            Ok(Canvas {
                dc,
                bitmap,
                old,
                bits: bits.cast(),
                width,
                height,
            })
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bitmap.into());
        }
    }
}

struct Painter {
    target: ID2D1DCRenderTarget,
    text: Text,
    canvas: Canvas,
    scale: f32,
    stack: Stack,
    was_moving: bool,
}

/// Makes text layouts, in the monitor's scale.
struct Text {
    factory: IDWriteFactory,
    scale: f32,
}

impl Text {
    fn layout(&self, text: &str, size: f32, weight: DWRITE_FONT_WEIGHT, width: f32) -> Result<(IDWriteTextLayout, DWRITE_TEXT_METRICS)> {
        let text: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let format = self.factory.CreateTextFormat(
                w!("Segoe UI"),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size * self.scale,
                w!("lt-LT"),
            )?;
            let layout = self.factory.CreateTextLayout(&text, &format, width, 10_000.0)?;
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut metrics)?;
            Ok((layout, metrics))
        }
    }

    /// `name  message`, the name in bold; returns the name's range too.
    fn chat(&self, line: &Line) -> Result<(IDWriteTextLayout, DWRITE_TEXT_METRICS, DWRITE_TEXT_RANGE)> {
        let width = (WIDTH - 2.0 * PAD_X) * self.scale;
        let size = if line.event.is_some() { SMALL } else { NORMAL };
        let (layout, mut metrics) = self.layout(&format!("{}  {}", line.name, line.text), size, DWRITE_FONT_WEIGHT_NORMAL, width)?;
        let name = DWRITE_TEXT_RANGE {
            startPosition: 0,
            length: line.name.encode_utf16().count() as u32,
        };
        unsafe {
            layout.SetFontWeight(DWRITE_FONT_WEIGHT_SEMI_BOLD, name)?;
            layout.GetMetrics(&mut metrics)?;
        }
        Ok((layout, metrics, name))
    }
}

impl Painter {
    fn new(scale: f32) -> Result<Painter> {
        let canvas = Canvas::new((WIDTH * scale) as i32, (HEIGHT * scale) as i32)?;
        let properties = D2D1_RENDER_TARGET_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            // One unit is one pixel; we scale ourselves.
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let target = d2d.CreateDCRenderTarget(&properties)?;
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            Ok(Painter {
                target,
                text: Text { factory, scale },
                canvas,
                scale,
                stack: Stack::default(),
                was_moving: false,
            })
        }
    }

    fn step(&mut self, now: Instant, lines: &[Line], corner: Corner) -> bool {
        let (text, scale) = (&self.text, self.scale);
        self.stack.step(now, lines, !corner.is_top(), GAP * scale, |l| {
            text.chat(l).map(|(_, m, _)| m.height).unwrap_or(NORMAL * scale) + 2.0 * pad_y(l) * scale
        })
    }

    fn brush(&self, [r, g, b]: [u8; 3], alpha: f32) -> Result<ID2D1SolidColorBrush> {
        let color = D2D1_COLOR_F {
            r: f32::from(r) / 255.0,
            g: f32::from(g) / 255.0,
            b: f32::from(b) / 255.0,
            a: alpha,
        };
        unsafe { self.target.CreateSolidColorBrush(&color, None) }
    }

    /// A rounded see-through panel with a faint edge; events have their accent colour.
    fn panel(&self, x: f32, y: f32, width: f32, height: f32, accent: Option<[u8; 3]>, alpha: f32) -> Result<()> {
        let radius = RADIUS * self.scale;
        let shape = |inset: f32| D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: x + inset,
                top: y + inset,
                right: x + width - inset,
                bottom: y + height - inset,
            },
            radiusX: radius,
            radiusY: radius,
        };
        let edge = match accent {
            Some(color) => self.brush(color, 0.9 * alpha)?,
            None => self.brush([0xFF; 3], 0.10 * alpha)?,
        };
        unsafe {
            self.target.FillRoundedRectangle(&shape(0.0), &self.brush(PANEL, 0.78 * alpha)?);
            if let Some(color) = accent {
                self.target.FillRoundedRectangle(&shape(0.0), &self.brush(color, 0.45 * alpha)?);
            }
            self.target.DrawRoundedRectangle(&shape(0.5), &edge, 1.0, None);
        }
        Ok(())
    }

    fn write(&self, layout: &IDWriteTextLayout, x: f32, y: f32, brush: &ID2D1SolidColorBrush) {
        unsafe {
            self.target
                .DrawTextLayout(Vector2 { X: x, Y: y }, layout, brush, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
        }
    }

    /// Returns the header's height.
    fn draw(&self, header: &Header, corner: Corner) -> Result<f32> {
        unsafe {
            let all = RECT {
                left: 0,
                top: 0,
                right: self.canvas.width,
                bottom: self.canvas.height,
            };
            self.target.BindDC(self.canvas.dc, &all)?;
            self.target.BeginDraw();
            self.target.Clear(Some(&D2D1_COLOR_F::default()));
            // Subpixel (ClearType) text needs an opaque background.
            self.target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let drawn = self.contents(header, corner);
            self.target.EndDraw(None, None)?;
            drawn
        }
    }

    fn contents(&self, header: &Header, corner: Corner) -> Result<f32> {
        let s = self.scale;
        let (width, height) = (self.canvas.width as f32, self.canvas.height as f32);
        let inner = width - 2.0 * PAD_X * s;

        // Header: twitch on the left, the capture's numbers on the right, people below.
        let (stats, stats_size) = self.text.layout(&header.stats, SMALL, DWRITE_FONT_WEIGHT_NORMAL, inner)?;
        let people = if header.people.is_empty() {
            None
        } else {
            Some(self.text.layout(&header.people, SMALL, DWRITE_FONT_WEIGHT_NORMAL, inner)?)
        };
        let people_height = people.as_ref().map_or(0.0, |(_, m)| m.height + 3.0 * s);
        let header_height = stats_size.height + people_height + 2.0 * PAD_Y * s;
        // Without Twitch it's only as wide as the numbers.
        let header_width = if header.twitch.is_some() {
            width
        } else {
            stats_size.width + 2.0 * PAD_X * s
        };
        let left = if corner.is_left() { 0.0 } else { width - header_width };
        let top = if corner.is_top() { 0.0 } else { height - header_height };
        self.panel(left, top, header_width, header_height, None, 1.0)?;
        let text_top = top + PAD_Y * s;
        let stats_color = if header.fps == 0 { WARN } else { MUTED };
        self.write(
            &stats,
            left + header_width - PAD_X * s - stats_size.width,
            text_top,
            &self.brush(stats_color, 1.0)?,
        );
        if let Some((live, summary)) = &header.twitch {
            let dot = D2D1_ELLIPSE {
                point: Vector2 {
                    X: left + (PAD_X + 4.0) * s,
                    Y: text_top + stats_size.height / 2.0,
                },
                radiusX: 4.0 * s,
                radiusY: 4.0 * s,
            };
            unsafe {
                self.target.FillEllipse(&dot, &self.brush(if *live { LIVE } else { MUTED }, 1.0)?);
            }
            let (summary, _) = self.text.layout(summary, SMALL, DWRITE_FONT_WEIGHT_SEMI_BOLD, inner)?;
            self.write(&summary, left + (PAD_X + 14.0) * s, text_top, &self.brush(WHITE, 1.0)?);
        }
        if let Some((people, _)) = &people {
            self.write(
                people,
                left + PAD_X * s,
                text_top + stats_size.height + 3.0 * s,
                &self.brush(MUTED, 1.0)?,
            );
        }

        // Chat cards slide in from the screen's edge.
        for c in &self.stack.cards {
            let slide = (1.0 - c.alpha) * 18.0 * s * if corner.is_left() { -1.0 } else { 1.0 };
            let y = if corner.is_top() {
                header_height + GAP * s + c.y
            } else {
                top - GAP * s - c.y - c.height
            };
            let (layout, size, name) = self.text.chat(&c.line)?;
            let card_width = size.width + 2.0 * PAD_X * s;
            let x = slide + if corner.is_left() { 0.0 } else { width - card_width };
            self.panel(x, y, card_width, c.height, c.line.event, c.alpha)?;
            unsafe {
                layout.SetDrawingEffect(&self.brush(c.line.color, c.alpha)?, name)?;
            }
            self.write(&layout, x + PAD_X * s, y + pad_y(&c.line) * s, &self.brush(WHITE, c.alpha)?);
        }
        Ok(header_height)
    }

    /// Make the bitmap the window.
    fn show(&self, h: HWND, at: POINT, opacity: f32) {
        let size = SIZE {
            cx: self.canvas.width,
            cy: self.canvas.height,
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: (opacity * 255.0) as u8,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        unsafe {
            let _ = UpdateLayeredWindow(
                h,
                None,
                Some(&at),
                Some(&size),
                Some(self.canvas.dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::{from_event, line};
    use serde_json::json;

    /// Draws the box for real and leaves `target/hud-*.ppm` to look at (CI keeps them).
    #[test]
    fn draws_the_box() {
        for (file, corner, scale) in [
            ("target/hud-top-right.ppm", Corner::TopRight, 2.0),
            ("target/hud-bottom-left.ppm", Corner::BottomLeft, 1.0),
        ] {
            let feed = Feed::default();
            feed.set_viewers(Some(23));
            feed.set_people(
                ["Jonas", "Ona", "Petras", "Žygis", "a", "b", "c", "d", "e"]
                    .map(String::from)
                    .to_vec(),
            );
            feed.push(line("Jonas", "#0000FF", "labas, kaip sekasi? 😀"));
            feed.push(line(
                "Žygis_LT",
                "#FF7F50",
                "Šitas žaidimas labai geras, o ši žinutė ilga ir turi netilpti į vieną eilutę 🔥",
            ));
            feed.push(line("ona", "", "gg"));
            for (kind, e) in [
                ("channel.follow", json!({"user_name": "Petras"})),
                ("channel.cheer", json!({"user_name": "Ona", "bits": 100})),
                (
                    "channel.raid",
                    json!({"from_broadcaster_user_name": "Kitas_Streameris", "viewers": 42}),
                ),
            ] {
                feed.push(from_event(kind, &e).unwrap());
            }
            let mut p = Painter::new(scale).unwrap();
            let lines = feed.recent(60, MAX_CARDS);
            let mut now = Instant::now();
            while p.step(now, &lines, corner) {
                now += Duration::from_millis(16);
            }
            p.draw(&Header::from(&feed, true, true, 144, 2.4), corner).unwrap();
            let (w, h) = (p.canvas.width as usize, p.canvas.height as usize);
            let pixels = unsafe { std::slice::from_raw_parts(p.canvas.bits, w * h * 4) };
            assert!(pixels.chunks(4).any(|px| px[3] == 0), "nothing see-through");
            assert!(pixels.chunks(4).any(|px| px[3] > 150), "nothing drawn");
            // Over a made-up game picture.
            let mut out = format!("P6 {w} {h} 255\n").into_bytes();
            for (i, px) in pixels.chunks(4).enumerate() {
                let (x, y) = (i % w, i / w);
                let back = [90 + x * 90 / w, 120 + y * 60 / h, 80 + (x + y) * 60 / (w + h)];
                for (c, b) in [2, 1, 0].into_iter().zip(back) {
                    out.push((usize::from(px[c]) + b * (255 - usize::from(px[3])) / 255).min(255) as u8);
                }
            }
            std::fs::write(file, out).unwrap();
        }
    }
}
