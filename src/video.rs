//! The owner's animation on the output without a game (`cover`): Windows' own media player decodes
//! it on the GPU and we copy each frame into our window's swap chain. Loops, without sound, and
//! stands still while a game covers it.

use std::cell::Cell;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Foundation::{Rect, TypedEventHandler};
use windows::Graphics::DirectX::Direct3D11::IDirect3DSurface;
use windows::Media::Core::MediaSource;
use windows::Media::Playback::MediaPlayer;
use windows::Storage::StorageFile;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::{DXGI_PRESENT, IDXGISurface, IDXGISwapChain1};
use windows::Win32::System::WinRT::Direct3D11::CreateDirect3D11SurfaceFromDXGISurface;
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::{HSTRING, Interface, Result};

use crate::layout::{self, Scale};
use crate::projector;

/// Posted to the window when a new frame is ready: call `Video::show`.
pub const WM_FRAME: u32 = WM_APP + 1;

pub struct Video {
    player: MediaPlayer,
    context: ID3D11DeviceContext,
    swap: IDXGISwapChain1,
    #[cfg(test)]
    back: ID3D11Texture2D,
    rtv: ID3D11RenderTargetView,
    surface: IDirect3DSurface,
    size: (u32, u32),
    playing: bool,
    failed: Arc<AtomicBool>,
    /// Frames in a row that couldn't be shown.
    lost: Cell<u32>,
}

impl Video {
    /// Starts playing `path` in the window. `failed` is set if it turns out later that it can't be played.
    pub fn open(path: &Path, hwnd: HWND, size: (u32, u32), failed: Arc<AtomicBool>) -> Result<Video> {
        unsafe {
            let _ = RoInitialize(RO_INIT_MULTITHREADED);
            let (device, context) = projector::create_device(D3D11_CREATE_DEVICE_VIDEO_SUPPORT)?;
            // The player works with our device on its own threads.
            let _ = device.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
            let swap = projector::create_swap_chain(&device, hwnd, size)?;
            let back: ID3D11Texture2D = swap.GetBuffer(0)?;
            let mut rtv = None;
            device.CreateRenderTargetView(&back, None, Some(&mut rtv))?;
            let rtv = rtv.ok_or_else(projector::fail)?;
            let surface = CreateDirect3D11SurfaceFromDXGISurface(&back.cast::<IDXGISurface>()?)?.cast()?;

            let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path))?.join()?;
            let player = MediaPlayer::new()?;
            // No media keys and no "now playing" for it.
            player.CommandManager()?.SetIsEnabled(false)?;
            player.SetIsMuted(true)?;
            player.SetIsLoopingEnabled(true)?;
            player.SetIsVideoFrameServerEnabled(true)?;
            let window = hwnd.0 as usize;
            player.VideoFrameAvailable(&TypedEventHandler::new(move |_, _| {
                let _ = PostMessageW(Some(HWND(window as *mut _)), WM_FRAME, WPARAM(0), LPARAM(0));
                Ok(())
            }))?;
            let gone = failed.clone();
            player.MediaFailed(&TypedEventHandler::new(move |_, _| {
                gone.store(true, Ordering::Relaxed);
                Ok(())
            }))?;
            player.SetSource(&MediaSource::CreateFromStorageFile(&file)?)?;
            player.Play()?;
            Ok(Video {
                player,
                context,
                swap,
                #[cfg(test)]
                back,
                rtv,
                surface,
                size,
                playing: true,
                failed,
                lost: Cell::new(0),
            })
        }
    }

    /// Copies the newest frame into the back buffer: whole, with black bars if its shape differs from the screen's.
    fn draw(&self) -> Result<()> {
        let session = self.player.PlaybackSession()?;
        let video = (session.NaturalVideoWidth()?, session.NaturalVideoHeight()?);
        let v = layout::place(Scale::Fit, video.0, video.1, self.size.0, self.size.1);
        unsafe { self.context.ClearRenderTargetView(&self.rtv, &[0.0, 0.0, 0.0, 1.0]) };
        let place = Rect {
            X: v.x,
            Y: v.y,
            Width: v.w,
            Height: v.h,
        };
        self.player.CopyFrameToVideoSurfaceWithTargetRectangle(&self.surface, place)
    }

    pub fn show(&self) {
        if self
            .draw()
            .and_then(|_| unsafe { self.swap.Present(0, DXGI_PRESENT(0)).ok() })
            .is_ok()
        {
            self.lost.set(0);
            return;
        }
        // One lost frame is nothing; a second of them (the graphics driver restarted) is a failure the owner should see.
        self.lost.set(self.lost.get() + 1);
        if self.lost.get() == 60 {
            self.failed.store(true, Ordering::Relaxed);
        }
    }

    /// Stands still while a game covers it, so that it costs the game nothing.
    pub fn play(&mut self, play: bool) {
        if play != self.playing {
            let done = if play { self.player.Play() } else { self.player.Pause() };
            if done.is_ok() {
                self.playing = play;
            }
        }
    }
}

impl Drop for Video {
    fn drop(&mut self) {
        let _ = self.player.Close();
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use windows::Win32::UI::WindowsAndMessaging::{DestroyWindow, DispatchMessageW, MSG, PM_REMOVE, PeekMessageW};
    use windows::core::w;

    use super::*;

    /// The middle and the top left pixel (BGRA) of what is in the back buffer.
    fn pixels(v: &Video) -> [[u8; 4]; 2] {
        unsafe {
            let device = v.context.GetDevice().unwrap();
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            v.back.GetDesc(&mut desc);
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.MiscFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            let mut copy = None;
            device.CreateTexture2D(&desc, None, Some(&mut copy)).unwrap();
            let copy = copy.unwrap();
            v.context.CopyResource(&copy, &v.back);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            v.context.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut map)).unwrap();
            let at = |x: u32, y: u32| *map.pData.cast::<u8>().add((y * map.RowPitch + x * 4) as usize).cast::<[u8; 4]>();
            [at(desc.Width / 2, desc.Height / 2), at(0, 0)]
        }
    }

    /// Plays a red 16:9 clip in a 4:3 window past its end: red in the middle, black bars, no failure.
    #[test]
    fn plays_in_a_loop() {
        let path = std::env::current_dir().unwrap().join("assets").join("test-red.mp4");
        let size = (400, 300);
        let class = w!("GameProjectorVideoTest");
        let hwnd = projector::cover_monitor(class, class, projector::wndproc, (0, 0, 400, 300)).unwrap();
        let failed = Arc::new(AtomicBool::new(false));
        let video = Video::open(&path, hwnd, size, failed.clone()).unwrap();
        let (start, mut frames, mut late) = (Instant::now(), 0, 0);
        while start.elapsed() < Duration::from_secs(5) {
            let mut msg = MSG::default();
            while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
                // WM_PAINT comes back until the window has handled it.
                unsafe { DispatchMessageW(&msg) };
                if msg.message == WM_FRAME {
                    video.draw().unwrap();
                    let [middle, corner] = pixels(&video);
                    assert!(middle[2] > 200 && middle[1] < 60 && middle[0] < 60, "not red: {middle:?}");
                    assert!(corner[..3].iter().all(|&c| c < 20), "no black bar: {corner:?}");
                    video.show();
                    frames += 1;
                    // The clip is 1 s long.
                    late += u32::from(start.elapsed() > Duration::from_secs(3));
                }
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(!failed.load(Ordering::Relaxed), "the player failed");
        assert!(frames > 0 && late > 0, "{frames} frames, {late} of them after the first loops");
        drop(video);
        unsafe { DestroyWindow(hwnd).unwrap() };
    }

    #[test]
    fn a_bad_file_fails() {
        let path = std::env::current_dir().unwrap().join("Cargo.toml");
        let class = w!("GameProjectorVideoTest");
        let hwnd = projector::cover_monitor(class, class, projector::wndproc, (0, 0, 64, 64)).unwrap();
        let failed = Arc::new(AtomicBool::new(false));
        let video = Video::open(&path, hwnd, (64, 64), failed.clone());
        let start = Instant::now();
        while video.is_ok() && !failed.load(Ordering::Relaxed) {
            assert!(start.elapsed() < Duration::from_secs(20), "no failure reported");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}
