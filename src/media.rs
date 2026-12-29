//! What Windows says is playing: the same as next to its volume buttons, so any browser or player.

use std::time::{Duration, SystemTime};

use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Storage::Streams::DataReader;
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows::core::Result;

use crate::song::{self, Playing, Source};

pub struct Media {
    manager: Option<Manager>,
    /// Where the last song came from.
    session: Option<Session>,
}

impl Media {
    /// On the thread that uses it.
    pub fn new() -> Media {
        unsafe {
            let _ = RoInitialize(RO_INIT_MULTITHREADED);
        }
        Media {
            manager: None,
            session: None,
        }
    }

    fn manager(&mut self) -> Result<Manager> {
        if let Some(m) = &self.manager {
            return Ok(m.clone());
        }
        let m = Manager::RequestAsync()?.join()?;
        self.manager = Some(m.clone());
        Ok(m)
    }

    fn look(&mut self) -> Result<Option<Playing>> {
        let manager = self.manager()?;
        // The one Windows prefers first, then the others.
        let current = manager.GetCurrentSession().ok();
        for session in current.into_iter().chain(manager.GetSessions()?) {
            if let Ok(Some(song)) = read(&session) {
                self.session = Some(session);
                return Ok(Some(song));
            }
        }
        Ok(None)
    }
}

impl Source for Media {
    fn song(&mut self) -> Option<Playing> {
        self.session = None;
        match self.look() {
            Ok(song) => song,
            Err(_) => {
                // Windows' media service may have been restarted: ask for it anew next time.
                self.manager = None;
                None
            }
        }
    }

    fn cover(&mut self) -> Option<Vec<u8>> {
        cover(self.session.as_ref()?).ok()
    }
}

/// `None`: paused, or not music.
fn read(session: &Session) -> Result<Option<Playing>> {
    if session.GetPlaybackInfo()?.PlaybackStatus()? != Status::Playing {
        return Ok(None);
    }
    let about = session.TryGetMediaPropertiesAsync()?.join()?;
    let Some((title, artist)) = song::tidy(&about.Title()?.to_string_lossy(), &about.Artist()?.to_string_lossy()) else {
        return Ok(None);
    };
    let (at, length) = place(session).unwrap_or_default();
    Ok(Some(Playing { title, artist, at, length }))
}

/// Seconds from the start and the whole length. Programs tell the place only now and then, so the time since is added.
fn place(session: &Session) -> Result<(f64, f64)> {
    let line = session.GetTimelineProperties()?;
    let seconds = |ticks: i64| ticks as f64 / 1e7;
    let length = seconds(line.EndTime()?.Duration - line.StartTime()?.Duration).max(0.0);
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
        .as_secs_f64();
    // Windows counts from 1601.
    let told = seconds(line.LastUpdatedTime()?.UniversalTime) - 11_644_473_600.0;
    let mut at = seconds(line.Position()?.Duration - line.StartTime()?.Duration);
    if told > 0.0 {
        let rate = session.GetPlaybackInfo()?.PlaybackRate().and_then(|r| r.Value()).unwrap_or(1.0);
        at += (now - told).max(0.0) * rate;
    }
    Ok((if length > 0.0 { at.clamp(0.0, length) } else { 0.0 }, length))
}

fn cover(session: &Session) -> Result<Vec<u8>> {
    let stream = session.TryGetMediaPropertiesAsync()?.join()?.Thumbnail()?.OpenReadAsync()?.join()?;
    let reader = DataReader::CreateDataReader(&stream)?;
    reader.LoadAsync(stream.Size()?.min(8 << 20) as u32)?.join()?;
    let mut bytes = vec![0; reader.UnconsumedBufferLength()? as usize];
    reader.ReadBytes(&mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use windows::Media::Core::MediaSource;
    use windows::Media::Playback::MediaPlayer;
    use windows::Media::{MediaPlaybackStatus, MediaPlaybackType};
    use windows::Storage::StorageFile;
    use windows::core::HSTRING;

    use super::*;

    /// A real player tells Windows its song the way a browser does; we read it back, tidied.
    #[test]
    fn reads_what_plays() {
        let mut media = Media::new();
        let path = std::env::current_dir().unwrap().join("assets").join("test-red.mp4");
        let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path.as_path()))
            .unwrap()
            .join()
            .unwrap();
        let player = MediaPlayer::new().unwrap();
        player.CommandManager().unwrap().SetIsEnabled(false).unwrap();
        player.SetIsMuted(true).unwrap();
        player.SetIsLoopingEnabled(true).unwrap();
        player.SetSource(&MediaSource::CreateFromStorageFile(&file).unwrap()).unwrap();
        let controls = player.SystemMediaTransportControls().unwrap();
        controls.SetIsEnabled(true).unwrap();
        controls.SetIsPlayEnabled(true).unwrap();
        controls.SetIsPauseEnabled(true).unwrap();
        let shown = controls.DisplayUpdater().unwrap();
        shown.SetType(MediaPlaybackType::Music).unwrap();
        let about = shown.MusicProperties().unwrap();
        about.SetTitle(&HSTRING::from("Band - Song (Official Video)")).unwrap();
        about.SetArtist(&HSTRING::from("BandVEVO")).unwrap();
        shown.Update().unwrap();
        player.Play().unwrap();
        controls.SetPlaybackStatus(MediaPlaybackStatus::Playing).unwrap();

        let start = Instant::now();
        let song = loop {
            if let Some(song) = media.song() {
                break song;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "nothing plays: {:?}", media.look());
            std::thread::sleep(Duration::from_millis(200));
        };
        assert_eq!((song.title.as_str(), song.artist.as_str()), ("Song", "Band"));

        controls.SetPlaybackStatus(MediaPlaybackStatus::Paused).unwrap();
        let start = Instant::now();
        while media.song().is_some() {
            assert!(start.elapsed() < Duration::from_secs(20), "still there when paused");
            std::thread::sleep(Duration::from_millis(200));
        }
        player.Close().unwrap();
    }
}
