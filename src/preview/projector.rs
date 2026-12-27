//! macOS preview of the control window: pretends to project (changing numbers); nothing is captured or shown.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread::JoinHandle;
use std::time::Duration;

pub use crate::shared::{Opts, Params, Shared};

pub fn spawn(_p: Params, shared: Arc<Shared>, ui: eframe::egui::Context) -> JoinHandle<()> {
    shared.stop.store(false, Ordering::SeqCst);
    shared.running.store(true, Ordering::SeqCst);
    shared.set_status("Peržiūra: vaizdas nerodomas");
    std::thread::spawn(move || {
        let mut tick = 0u32;
        while !shared.stop.load(Ordering::SeqCst) {
            // Once a second, but stop within 100 ms.
            if tick.is_multiple_of(10) {
                let n = tick / 10;
                shared.fps.store(140 + n * 7 % 11, Ordering::Relaxed);
                shared.dropped.store(n % 3, Ordering::Relaxed);
                shared.latency_us.store(1500 + n * 370 % 900, Ordering::Relaxed);
                ui.request_repaint();
            }
            tick = tick.wrapping_add(1);
            std::thread::sleep(Duration::from_millis(100));
        }
        shared.set_status("Sustabdyta");
        shared.fps.store(0, Ordering::Relaxed);
        shared.dropped.store(0, Ordering::Relaxed);
        shared.latency_us.store(0, Ordering::Relaxed);
        shared.running.store(false, Ordering::SeqCst);
        ui.request_repaint();
    })
}
