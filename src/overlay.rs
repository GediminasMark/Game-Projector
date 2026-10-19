//! Alert banners drawn with Direct2D/DirectWrite straight onto the output swap chain, on top of
//! the game picture: one alert at a time, sliding in from the top, held, then sliding out.

use std::time::Instant;

use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1, D2D1_DEVICE_CONTEXT_OPTIONS_NONE,
    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
    D2D1CreateFactory, ID2D1Bitmap1, ID2D1DeviceContext, ID2D1Factory1, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_BOLD,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_METRICS, DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory,
    IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::{IDXGIDevice, IDXGISurface, IDXGISwapChain1};
use windows::core::{Result, w};
use windows_numerics::Vector2;

use crate::alerts::{Alert, Queue};

/// Seconds: slide in, total on screen, slide out, gap before the next.
const IN: f32 = 0.35;
const SHOWN: f32 = 5.0;
const OUT: f32 = 0.35;
const GAP: f32 = 0.4;

struct Showing {
    alert: Alert,
    since: Instant,
    name: IDWriteTextLayout,
    action: IDWriteTextLayout,
    message: Option<IDWriteTextLayout>,
}

pub struct Overlay {
    dc: ID2D1DeviceContext,
    _target: ID2D1Bitmap1,
    dwrite: IDWriteFactory,
    name_fmt: IDWriteTextFormat,
    action_fmt: IDWriteTextFormat,
    message_fmt: IDWriteTextFormat,
    brush: ID2D1SolidColorBrush,
    /// 1.0 at 1080p.
    scale: f32,
    width: f32,
    showing: Option<Showing>,
    /// When the last alert left (for the gap).
    idle_since: Instant,
}

fn color(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

impl Overlay {
    pub fn new(dxgi: &IDXGIDevice, swap: &IDXGISwapChain1, width: i32, height: i32) -> Result<Overlay> {
        unsafe {
            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let device = factory.CreateDevice(dxgi)?;
            let dc = device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            // The swap chain's back buffer as the drawing target (D3D11 keeps buffer 0 pointing
            // at the current back buffer across flips).
            let surface: IDXGISurface = swap.GetBuffer(0)?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                ..Default::default()
            };
            let target = dc.CreateBitmapFromDxgiSurface(&surface, Some(&props))?;
            dc.SetTarget(&target);
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);

            let scale = (height as f32 / 1080.0).max(0.5);
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let format = |weight: DWRITE_FONT_WEIGHT, size: f32| -> Result<IDWriteTextFormat> {
                dwrite.CreateTextFormat(
                    w!("Segoe UI"),
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size * scale,
                    w!("en-us"),
                )
            };
            let name_fmt = format(DWRITE_FONT_WEIGHT_BOLD, 44.0)?;
            let action_fmt = format(DWRITE_FONT_WEIGHT_SEMI_BOLD, 28.0)?;
            let message_fmt = format(DWRITE_FONT_WEIGHT_NORMAL, 22.0)?;
            name_fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            action_fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            let brush = dc.CreateSolidColorBrush(&color(1.0, 1.0, 1.0, 1.0), None)?;
            Ok(Overlay {
                dc,
                _target: target,
                dwrite,
                name_fmt,
                action_fmt,
                message_fmt,
                brush,
                scale,
                width: width as f32,
                showing: None,
                idle_since: Instant::now(),
            })
        }
    }

    fn layout(&self, text: &str, format: &IDWriteTextFormat, max_width: f32) -> Result<IDWriteTextLayout> {
        let utf16: Vec<u16> = text.encode_utf16().collect();
        unsafe { self.dwrite.CreateTextLayout(&utf16, format, max_width, 2000.0) }
    }

    fn start(&mut self, alert: Alert) -> Result<()> {
        let max = 1100.0 * self.scale;
        let name = self.layout(&alert.name, &self.name_fmt, max)?;
        let action = self.layout(&alert.action, &self.action_fmt, max)?;
        let message = match alert.message.as_deref() {
            Some(m) => Some(self.layout(m, &self.message_fmt, 900.0 * self.scale)?),
            None => None,
        };
        self.showing = Some(Showing {
            alert,
            since: Instant::now(),
            name,
            action,
            message,
        });
        Ok(())
    }

    /// Draw the current alert (taking the next one from `queue` when free). Call between the
    /// game draw and Present.
    pub fn draw(&mut self, queue: &Queue) -> Result<()> {
        if self.showing.as_ref().is_some_and(|s| s.since.elapsed().as_secs_f32() > SHOWN) {
            self.showing = None;
            self.idle_since = Instant::now();
        }
        if self.showing.is_none()
            && self.idle_since.elapsed().as_secs_f32() > GAP
            && let Some(next) = queue.pop()
        {
            self.start(next)?;
        }
        let Some(s) = &self.showing else { return Ok(()) };

        let t = s.since.elapsed().as_secs_f32();
        let shown = if t < IN {
            ease_out(t / IN)
        } else if t > SHOWN - OUT {
            1.0 - ease_out((t - (SHOWN - OUT)) / OUT)
        } else {
            1.0
        };

        unsafe {
            let k = self.scale;
            let metrics = |l: &IDWriteTextLayout| {
                let mut m = DWRITE_TEXT_METRICS::default();
                match l.GetMetrics(&mut m) {
                    Ok(()) => (m.widthIncludingTrailingWhitespace, m.height),
                    Err(_) => (0.0, 0.0),
                }
            };
            let (nw, nh) = metrics(&s.name);
            let (aw, ah) = metrics(&s.action);
            let (mw, mh) = s.message.as_ref().map(metrics).unwrap_or((0.0, 0.0));
            let pad = 28.0 * k;
            let stripe = 10.0 * k;
            let gap = if s.message.is_some() { 10.0 * k } else { 0.0 };
            let inner_w = nw.max(aw).max(mw);
            let panel_w = (inner_w + pad * 2.0 + stripe).max(420.0 * k);
            let panel_h = nh + ah + gap + mh + pad * 1.6;
            let left = ((self.width - panel_w) / 2.0).round();
            // Slides down from above the screen edge.
            let top = (40.0 * k - (1.0 - shown) * (panel_h + 60.0 * k)).round();

            let (r, g, b) = s.alert.kind.color();
            self.dc.BeginDraw();
            self.brush.SetOpacity(shown);
            // Shadow, panel, accent stripe.
            let rounded = |l: f32, t: f32, w: f32, h: f32, radius: f32| D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: l,
                    top: t,
                    right: l + w,
                    bottom: t + h,
                },
                radiusX: radius,
                radiusY: radius,
            };
            self.brush.SetColor(&color(0.0, 0.0, 0.0, 0.35));
            self.dc
                .FillRoundedRectangle(&rounded(left + 4.0 * k, top + 6.0 * k, panel_w, panel_h, 18.0 * k), &self.brush);
            self.brush.SetColor(&color(0.07, 0.07, 0.09, 0.92));
            self.dc
                .FillRoundedRectangle(&rounded(left, top, panel_w, panel_h, 18.0 * k), &self.brush);
            self.brush.SetColor(&color(r, g, b, 1.0));
            self.dc
                .FillRoundedRectangle(&rounded(left, top, stripe * 2.0, panel_h, 18.0 * k), &self.brush);
            self.brush.SetColor(&color(0.07, 0.07, 0.09, 1.0));
            self.dc.FillRectangle(
                &D2D_RECT_F {
                    left: left + stripe,
                    top,
                    right: left + stripe * 2.0,
                    bottom: top + panel_h,
                },
                &self.brush,
            );

            // Text: name in the accent colour, action white, message grey.
            let x = left + stripe + pad;
            let mut y = top + pad * 0.8;
            self.brush.SetColor(&color(r * 0.6 + 0.4, g * 0.6 + 0.4, b * 0.6 + 0.4, 1.0));
            self.dc.DrawTextLayout(
                Vector2 { X: x, Y: y },
                &s.name,
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            );
            y += nh;
            self.brush.SetColor(&color(1.0, 1.0, 1.0, 1.0));
            self.dc.DrawTextLayout(
                Vector2 { X: x, Y: y },
                &s.action,
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            );
            y += ah + gap;
            if let Some(m) = &s.message {
                self.brush.SetColor(&color(0.75, 0.75, 0.78, 1.0));
                self.dc
                    .DrawTextLayout(Vector2 { X: x, Y: y }, m, &self.brush, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
            }
            self.dc.EndDraw(None, None)?;
        }
        Ok(())
    }
}
