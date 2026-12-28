//! The projector: captures the game with Windows Graphics Capture and draws each new frame on the
//! output monitor. Everything stays on the GPU: the captured texture is copied (cropped) into our
//! own texture and drawn with one fullscreen triangle into a flip-model swap chain. Each captured
//! frame is presented as soon as it arrives (sync interval 0: DWM shows the newest one at the
//! output's vsync), so no game frame waits a whole output refresh.
//!
//! It follows the game by executable: when the window closes, it waits (black output) and attaches
//! again when the game comes back. Another game picked in the list (`Shared::pick`) is switched to
//! without a restart. Every second it re-checks what to capture (window or, in Auto,
//! the monitor when the game is fullscreen; SDR or HDR) and re-attaches when that changed.
//! Runs on its own thread with its own window.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HMODULE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST, ID3DBlob};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_MWA_NO_ALT_ENTER, DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_DISCARD,
    DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice, IDXGIFactory2, IDXGISwapChain1,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateEventW, SetEvent};
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, PCSTR, PCWSTR, Result, w};

use crate::config::CaptureMode;
use crate::layout;
pub use crate::shared::{Opts, Params, Shared};
use crate::sys;

pub fn spawn(p: Params, shared: Arc<Shared>, ui: eframe::egui::Context) -> JoinHandle<()> {
    shared.stop.store(false, Ordering::SeqCst);
    shared.running.store(true, Ordering::SeqCst);
    shared.set_status("Paleidžiama…");
    std::thread::Builder::new()
        .name("projector".into())
        .spawn(move || {
            match run(&p, &shared, &ui) {
                Ok(reason) => shared.set_status(reason),
                Err(e) => shared.set_status(format!("Klaida: {}", e.message())),
            }
            shared.game.store(0, Ordering::Relaxed);
            shared.fps.store(0, Ordering::Relaxed);
            shared.dropped.store(0, Ordering::Relaxed);
            shared.latency_us.store(0, Ordering::Relaxed);
            shared.running.store(false, Ordering::SeqCst);
            ui.request_repaint();
        })
        .unwrap_or_else(|_| std::thread::spawn(|| {}))
}

/// `hdr` > 0.5: the input is scRGB (linear, 1.0 = 80 nits); divide by the SDR white level,
/// roll off highlights above a knee (hue-preserving, on the brightest channel) and encode sRGB.
/// Otherwise the input is already SDR BGRA and passes through.
const SHADER: &str = r#"
Texture2D tex : register(t0);
SamplerState smp : register(s0);
cbuffer C : register(b0) { float hdr; float white; float2 pad; };
struct V { float4 pos : SV_Position; float2 uv : TEXCOORD0; };
V vs(uint id : SV_VertexID) {
    V o;
    float2 uv = float2((id << 1) & 2, id & 2);
    o.pos = float4(uv * float2(2, -2) + float2(-1, 1), 0, 1);
    o.uv = uv;
    return o;
}
float3 srgb(float3 c) {
    return c <= 0.0031308 ? c * 12.92 : 1.055 * pow(c, 1.0 / 2.4) - 0.055;
}
float4 ps(V i) : SV_Target {
    float3 c = tex.Sample(smp, i.uv).rgb;
    if (hdr > 0.5) {
        c = max(c, 0) / white;
        float m = max(max(c.r, c.g), c.b);
        const float k = 0.8;
        if (m > k) {
            float t = k + (1 - k) * (1 - exp(-(m - k) / (1 - k)));
            c *= t / m;
        }
        c = srgb(saturate(c));
    }
    return float4(c, 1);
}
"#;

fn compile(entry: PCSTR, target: PCSTR) -> Result<ID3DBlob> {
    let mut code = None;
    let mut errors = None;
    let r = unsafe {
        D3DCompile(
            SHADER.as_ptr().cast(),
            SHADER.len(),
            PCSTR::null(),
            None,
            None,
            entry,
            target,
            0,
            0,
            &mut code,
            Some(&mut errors),
        )
    };
    if let Err(e) = r {
        let msg = errors
            .map(|b: ID3DBlob| unsafe {
                String::from_utf8_lossy(std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize())).into_owned()
            })
            .unwrap_or_default();
        return Err(windows::core::Error::new(e.code(), msg));
    }
    code.ok_or_else(fail)
}

pub fn fail() -> windows::core::Error {
    windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL)
}

fn blob(b: &ID3DBlob) -> &[u8] {
    unsafe { std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize()) }
}

type WndProc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

pub unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            // Never take focus from the game, never show a cursor.
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_SETCURSOR => {
                SetCursor(None);
                LRESULT(1)
            }
            WM_CLOSE => LRESULT(0),
            _ => DefWindowProcW(h, msg, wp, lp),
        }
    }
}

pub const OUTPUT_CLASS: PCWSTR = w!("GameProjectorOutput");

/// A borderless, topmost window over a whole monitor (`left, top, width, height`) that never takes focus.
pub fn cover_monitor(class_name: PCWSTR, title: PCWSTR, wndproc: WndProc, (x, y, w, h): (i32, i32, i32, i32)) -> Result<HWND> {
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            lpszClassName: class_name,
            ..Default::default()
        };
        // A second Start registers again and gets "already exists": fine.
        RegisterClassExW(&class);
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class_name,
            title,
            WS_POPUP,
            x,
            y,
            w,
            h,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        Ok(hwnd)
    }
}

/// The graphics card's D3D11 device, BGRA for interop with WinRT (capture, video).
pub fn create_device(flags: D3D11_CREATE_DEVICE_FLAG) -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let mut device = None;
    let mut context = None;
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | flags,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )?;
    }
    Ok((device.ok_or_else(fail)?, context.ok_or_else(fail)?))
}

/// Flip-model swap chain for a window that covers a monitor.
pub fn create_swap_chain(device: &ID3D11Device, hwnd: HWND, (width, height): (u32, u32)) -> Result<IDXGISwapChain1> {
    let desc = DXGI_SWAP_CHAIN_DESC1 {
        Width: width,
        Height: height,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: 3,
        Scaling: DXGI_SCALING_STRETCH,
        SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
        AlphaMode: DXGI_ALPHA_MODE_IGNORE,
        ..Default::default()
    };
    unsafe {
        let factory: IDXGIFactory2 = device.cast::<IDXGIDevice>()?.GetAdapter()?.GetParent()?;
        let swap = factory.CreateSwapChainForHwnd(device, hwnd, &desc, None, None)?;
        let _ = factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER);
        Ok(swap)
    }
}

/// Our copy of the latest frame (the cropped part of it).
struct Frame {
    tex: ID3D11Texture2D,
    srv: ID3D11ShaderResourceView,
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
}

fn make_frame(device: &ID3D11Device, width: u32, height: u32, format: DXGI_FORMAT) -> Result<Frame> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        ..Default::default()
    };
    let mut tex = None;
    let mut srv = None;
    unsafe {
        device.CreateTexture2D(&desc, None, Some(&mut tex))?;
        let tex = tex.ok_or_else(fail)?;
        device.CreateShaderResourceView(&tex, None, Some(&mut srv))?;
        let srv = srv.ok_or_else(fail)?;
        Ok(Frame {
            tex,
            srv,
            width,
            height,
            format,
        })
    }
}

/// Capture frame pool size: room for the frame we're copying plus ones arriving meanwhile.
const BUFFERS: i32 = 3;
/// Longest sleep without a new frame: how soon Stop and changed settings take effect.
const IDLE_MS: u32 = 50;
/// How often to re-check the game window, fullscreen state and HDR.
const CHECK: Duration = Duration::from_secs(1);

/// A Win32 event handle closed on drop.
struct Event(HANDLE);

impl Drop for Event {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// What to capture: decided from the game window and the options.
#[derive(Clone, Copy, PartialEq)]
struct Want {
    game: usize,
    monitor: bool,
    /// The monitor's handle when capturing the monitor (follows the game to another one), else 0.
    screen: usize,
    /// SDR white level when the game's monitor is in HDR (capture FP16 and tone-map).
    hdr: Option<f32>,
}

fn want(game: usize, o: &Opts) -> Want {
    let monitor = match o.mode {
        CaptureMode::Window => false,
        CaptureMode::Monitor => true,
        CaptureMode::Auto => sys::covers_monitor(game),
    };
    let hdr = if o.hdr {
        sys::monitor_of(game).and_then(|d| sys::hdr_white(&d))
    } else {
        None
    };
    let screen = if monitor { sys::monitor_handle(game).0 as usize } else { 0 };
    Want {
        game,
        monitor,
        screen,
        hdr,
    }
}

/// A running capture session; closed on drop.
struct Capture {
    want: Want,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    format: DirectXPixelFormat,
    size: SizeInt32,
    cursor: bool,
}

impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

fn attach(device: &IDirect3DDevice, want: Want, cursor: bool, arrived: &Event) -> Result<Capture> {
    unsafe {
        let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        let item: GraphicsCaptureItem = if want.monitor {
            interop.CreateForMonitor(sys::monitor_handle(want.game))?
        } else {
            interop.CreateForWindow(sys::hwnd(want.game))?
        };
        let format = if want.hdr.is_some() {
            DirectXPixelFormat::R16G16B16A16Float
        } else {
            DirectXPixelFormat::B8G8R8A8UIntNormalized
        };
        let size = item.Size()?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(device, format, BUFFERS, size)?;
        // Wake the loop when a frame arrives (the handler runs on a capture thread).
        let raw = arrived.0.0 as usize;
        pool.FrameArrived(&TypedEventHandler::new(move |_, _| {
            let _ = SetEvent(HANDLE(raw as *mut core::ffi::c_void));
            Ok(())
        }))?;
        let session = pool.CreateCaptureSession(&item)?;
        let _ = session.SetIsCursorCaptureEnabled(cursor);
        // Windows 11: no yellow border around the captured window (ignored where unsupported).
        let _ = session.SetIsBorderRequired(false);
        // Windows 11 24H2+: don't let WGC throttle updates (ignored where unsupported).
        let _ = session.SetMinUpdateInterval(TimeSpan { Duration: 10_000 });
        session.StartCapture()?;
        Ok(Capture {
            want,
            pool,
            session,
            format,
            size,
            cursor,
        })
    }
}

fn describe(want: &Want) -> String {
    let what = if want.monitor { "monitorius" } else { "langas" };
    let hdr = if want.hdr.is_some() { " · HDR→SDR" } else { "" };
    format!("Veikia · {what}{hdr}")
}

/// Runs until stopped (or the output goes away); returns why it stopped.
fn run(p: &Params, shared: &Shared, ui: &eframe::egui::Context) -> Result<String> {
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);

        let (device, context) = create_device(D3D11_CREATE_DEVICE_FLAG(0))?;
        let dxgi: IDXGIDevice = device.cast()?;
        // Highest GPU thread priority (like OBS), so a game pinning the GPU at 100 % doesn't starve
        // our copy + draw. Only takes with the process-level priority from `sys::boost_priority`.
        let _ = dxgi.SetGPUThreadPriority(7);
        let winrt_device: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&dxgi)?.cast()?;
        if !GraphicsCaptureSession::IsSupported()? {
            return Ok("Šis Windows nepalaiko Graphics Capture (reikia Windows 10 1903+)".into());
        }
        // Auto-reset event the frame pools signal; outlives every capture.
        let arrived = Event(CreateEventW(None, false, false, None)?);

        // Output: a borderless, topmost, never-focused window covering the output monitor.
        let place = (p.left, p.top, p.width, p.height);
        let hwnd = cover_monitor(OUTPUT_CLASS, w!("Game Projector output"), wndproc, place)?;
        let mut visible = true;
        let swap = create_swap_chain(&device, hwnd, (p.width as u32, p.height as u32))?;
        let back: ID3D11Texture2D = swap.GetBuffer(0)?;
        let mut rtv = None;
        device.CreateRenderTargetView(&back, None, Some(&mut rtv))?;
        let rtv = rtv.ok_or_else(fail)?;

        // Pipeline: one fullscreen triangle sampling our frame copy.
        let vs_blob = compile(PCSTR(c"vs".as_ptr().cast()), PCSTR(c"vs_5_0".as_ptr().cast()))?;
        let ps_blob = compile(PCSTR(c"ps".as_ptr().cast()), PCSTR(c"ps_5_0".as_ptr().cast()))?;
        let mut vs = None;
        let mut ps = None;
        device.CreateVertexShader(blob(&vs_blob), None, Some(&mut vs))?;
        device.CreatePixelShader(blob(&ps_blob), None, Some(&mut ps))?;
        let sampler = |filter| -> Result<Option<ID3D11SamplerState>> {
            let desc = D3D11_SAMPLER_DESC {
                Filter: filter,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                MaxLOD: f32::MAX,
                ..Default::default()
            };
            let mut s = None;
            device.CreateSamplerState(&desc, Some(&mut s))?;
            Ok(s)
        };
        let linear = sampler(D3D11_FILTER_MIN_MAG_MIP_LINEAR)?;
        let point = sampler(D3D11_FILTER_MIN_MAG_MIP_POINT)?;
        // Shader constants: [hdr, white, -, -].
        let cb_desc = D3D11_BUFFER_DESC {
            ByteWidth: 16,
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
            ..Default::default()
        };
        let mut cb = None;
        device.CreateBuffer(&cb_desc, None, Some(&mut cb))?;
        let cb = cb.ok_or_else(fail)?;
        let mut cb_now = [-1.0f32; 4];

        let mut exe = p.exe.clone();
        let mut game = p.hint.filter(|&h| sys::is_window_alive(h)).or_else(|| sys::find_window(&exe));
        let mut cap: Option<Capture> = None;
        let mut frame: Option<Frame> = None;
        // The game's client area inside the captured window (no title bar or borders).
        let mut client: Option<(u32, u32, u32, u32)> = None;
        // Minimised: no new frames, and the last one is old.
        let mut minimized = false;
        let mut last_check: Option<Instant> = None;
        // The status shown for the current capture, so it's only set when it changes.
        let mut told: Option<String> = None;
        let mut msg = MSG::default();
        let (mut count, mut dropped, mut lat_sum, mut lat_n) = (0u32, 0u32, 0i64, 0i64);
        let mut second = Instant::now();
        ui.request_repaint();

        let reason = loop {
            // Sleep until a new frame (or a window message); the timeout picks up Stop
            // and changed settings while the game picture is static.
            let _ = MsgWaitForMultipleObjects(Some(&[arrived.0]), false, IDLE_MS, QS_ALLINPUT);
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if shared.stop.load(Ordering::SeqCst) {
                break "Sustabdyta".to_string();
            }
            let opts = shared.opts();

            // Another game was picked: drop this one's picture and attach below.
            if let Some((picked, h)) = shared.pick.lock().ok().and_then(|mut p| p.take()) {
                exe = picked;
                game = Some(h);
                cap = None;
                frame = None;
                last_check = None;
            }

            // The game went away: black output until it's back.
            if game.is_some_and(|g| !sys::is_window_alive(g)) {
                game = None;
                cap = None;
                frame = None;
                last_check = None;
            }
            if last_check.is_none_or(|t| t.elapsed() >= CHECK) {
                last_check = Some(Instant::now());
                // Other topmost windows (taskbar replacements such as Smooth) may have come out above the output.
                let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                if game.is_none() {
                    game = sys::find_window(&exe);
                }
                shared.game.store(game.unwrap_or(0), Ordering::Relaxed);
                match game {
                    Some(g) => {
                        let w = want(g, &opts);
                        minimized = !w.monitor && sys::is_minimized(g);
                        if cap.as_ref().is_none_or(|c| c.want != w) {
                            cap = None;
                            told = None;
                            match attach(&winrt_device, w, opts.cursor, &arrived) {
                                Ok(c) => cap = Some(c),
                                Err(e) => shared.set_status(format!("Nepavyko pradėti fiksavimo: {}", e.message())),
                            }
                        }
                        if cap.is_some() {
                            // Windows delivers no frames of a minimised window: say so instead of "running".
                            let status = if minimized {
                                "Žaidimas sumažintas: vaizdo nėra, kol jo neatidarysi (padeda borderless režimas)".into()
                            } else {
                                describe(&w)
                            };
                            if told.as_ref() != Some(&status) {
                                shared.set_status(status.clone());
                                told = Some(status);
                            }
                        }
                        client = if opts.client_only && !w.monitor {
                            sys::client_area(g)
                        } else {
                            None
                        };
                    }
                    None => shared.set_status(format!("Laukiama žaidimo ({exe})…")),
                }
                ui.request_repaint();
            }
            if let Some(c) = cap.as_mut()
                && c.cursor != opts.cursor
            {
                let _ = c.session.SetIsCursorCaptureEnabled(opts.cursor);
                c.cursor = opts.cursor;
            }

            // Newest captured frame (older ones go straight back to the pool).
            if let Some(c) = cap.as_mut() {
                let mut latest = None;
                while let Ok(f) = c.pool.TryGetNextFrame() {
                    if let Some(old) = latest.replace(f) {
                        let _ = old.Close();
                        dropped += 1;
                    }
                }
                if let Some(f) = latest {
                    count += 1;
                    if let Ok(t) = f.SystemRelativeTime() {
                        let lat = sys::now_100ns() - t.Duration;
                        if (0..10_000_000).contains(&lat) {
                            lat_sum += lat;
                            lat_n += 1;
                        }
                    }
                    let size = f.ContentSize()?;
                    if size.Width != c.size.Width || size.Height != c.size.Height {
                        // The game window changed size: follow it.
                        c.size = SizeInt32 {
                            Width: size.Width.max(1),
                            Height: size.Height.max(1),
                        };
                        c.pool.Recreate(&winrt_device, c.format, BUFFERS, c.size)?;
                    }
                    let access: IDirect3DDxgiInterfaceAccess = f.Surface()?.cast()?;
                    let src: ID3D11Texture2D = access.GetInterface()?;
                    let mut src_desc = D3D11_TEXTURE2D_DESC::default();
                    src.GetDesc(&mut src_desc);
                    let cw = (size.Width.max(1) as u32).min(src_desc.Width);
                    let ch = (size.Height.max(1) as u32).min(src_desc.Height);
                    // Client area (if it fits the frame), then the user's crop.
                    let area = client.filter(|&(x, y, w, h)| x + w <= cw && y + h <= ch).unwrap_or((0, 0, cw, ch));
                    let (x, y, w, h) = layout::crop_rect(area, opts.crop);
                    if frame
                        .as_ref()
                        .is_none_or(|fr| fr.width != w || fr.height != h || fr.format != src_desc.Format)
                    {
                        frame = Some(make_frame(&device, w, h, src_desc.Format)?);
                    }
                    if let Some(fr) = &frame {
                        let region = D3D11_BOX {
                            left: x,
                            top: y,
                            front: 0,
                            right: x + w,
                            bottom: y + h,
                            back: 1,
                        };
                        context.CopySubresourceRegion(&fr.tex, 0, 0, 0, 0, &src, 0, Some(&region));
                    }
                    let _ = f.Close();
                }
            }

            // With nothing to show, what covers the desktop below is seen instead.
            let show = !shared.cover.load(Ordering::Relaxed) || (frame.is_some() && !minimized);
            if show != visible {
                visible = show;
                let _ = ShowWindow(hwnd, if show { SW_SHOWNOACTIVATE } else { SW_HIDE });
                if show {
                    // Right away over the cover, which was on top meanwhile.
                    let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                }
            }

            // Draw. Present unbinds the back buffer: bind it every time.
            context.OMSetRenderTargets(Some(&[Some(rtv.clone())]), None);
            context.ClearRenderTargetView(&rtv, &[0.0, 0.0, 0.0, 1.0]);
            if let Some(fr) = &frame {
                let hdr = cap
                    .as_ref()
                    .and_then(|c| c.want.hdr)
                    .filter(|_| fr.format == DXGI_FORMAT_R16G16B16A16_FLOAT);
                let consts = [if hdr.is_some() { 1.0 } else { 0.0 }, hdr.unwrap_or(1.0), 0.0, 0.0];
                if consts != cb_now {
                    context.UpdateSubresource(&cb, 0, None, consts.as_ptr().cast(), 0, 0);
                    cb_now = consts;
                }
                let at = layout::place(opts.scale, fr.width, fr.height, p.width as u32, p.height as u32);
                context.RSSetViewports(Some(&[D3D11_VIEWPORT {
                    TopLeftX: at.x,
                    TopLeftY: at.y,
                    Width: at.w,
                    Height: at.h,
                    MinDepth: 0.0,
                    MaxDepth: 1.0,
                }]));
                context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                context.VSSetShader(vs.as_ref(), None);
                context.PSSetShader(ps.as_ref(), None);
                context.PSSetConstantBuffers(0, Some(&[Some(cb.clone())]));
                context.PSSetShaderResources(0, Some(&[Some(fr.srv.clone())]));
                context.PSSetSamplers(0, Some(&[if at.point { point.clone() } else { linear.clone() }]));
                context.Draw(3, 0);
            }
            // Don't wait for vsync: DWM shows the newest presented frame at the output's next refresh.
            let hr = swap.Present(0, DXGI_PRESENT(0));
            if hr.is_err() {
                break format!("Ekranas atsijungė ({hr:?})");
            }

            if second.elapsed().as_secs_f32() >= 1.0 {
                shared.fps.store(count, Ordering::Relaxed);
                shared.dropped.store(dropped, Ordering::Relaxed);
                let lat_us = if lat_n > 0 { (lat_sum / lat_n / 10) as u32 } else { 0 };
                shared.latency_us.store(lat_us, Ordering::Relaxed);
                (count, dropped, lat_sum, lat_n) = (0, 0, 0, 0);
                second = Instant::now();
                ui.request_repaint();
            }
        };

        drop(cap);
        let _ = DestroyWindow(hwnd);
        Ok(reason)
    }
}
