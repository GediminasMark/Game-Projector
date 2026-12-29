//! macOS preview: a made-up song, so that the way to Apex Watcher can be tried.

use std::time::Instant;

use crate::song::{self, Playing, Source};

pub struct Media(Instant);

impl Media {
    pub fn new() -> Media {
        Media(Instant::now())
    }
}

impl Source for Media {
    fn song(&mut self) -> Option<Playing> {
        let t = self.0.elapsed().as_secs_f64();
        let (title, artist) = [
            ("Atlikėjas - Dainos pavadinimas (Official Video)", "AtlikejasVEVO"),
            (
                "Labai ilgas dainos pavadinimas, kuris netelpa į lentelę",
                "Atlikėjas ir kviestinis svečias",
            ),
        ][(t / 20.0) as usize % 2];
        let (title, artist) = song::tidy(title, artist)?;
        Some(Playing {
            title,
            artist,
            at: t % 20.0,
            length: 20.0,
        })
    }

    fn cover(&mut self) -> Option<Vec<u8>> {
        Some(include_bytes!("../../assets/icon.png").to_vec())
    }
}
