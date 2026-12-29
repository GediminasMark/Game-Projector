//! What plays on this PC (`media`), sent to Apex Watcher on the stream PC, which shows it in the scene "Music".
//! We connect to it, so Windows' firewall has nothing to ask. Lines of JSON go there; a `1` or a `0` comes back:
//! whether that scene is open. While it isn't, nothing is read and no title leaves this PC.
//! What viewers buy with channel points (`Orders`) goes the same way, always: the stream's mascot does it.

use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine;

use crate::media::Media;

const PORT: u16 = 28197;
/// The cover's side in pixels.
const COVER: u32 = 176;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Playing {
    pub title: String,
    pub artist: String,
    /// Seconds from the start, and the whole length (0: not known).
    pub at: f64,
    pub length: f64,
}

/// Where the song comes from: `Media`, or made up in the tests.
pub trait Source {
    /// The song that plays now; `None` when nothing does.
    fn song(&mut self) -> Option<Playing>;
    /// Its picture as a file (JPEG, PNG…).
    fn cover(&mut self) -> Option<Vec<u8>>;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Off,
    Searching,
    Connected,
}

/// Bought with channel points and not sent yet: filled by `twitch`, emptied by the thread here.
#[derive(Default)]
pub struct Orders {
    waiting: Mutex<VecDeque<(Instant, String)>>,
    /// Twitch tells us about purchases now.
    pub live: AtomicBool,
}

impl Orders {
    const MAX: usize = 20;
    const KEEP: Duration = Duration::from_secs(600);

    /// `event`: Twitch's redemption event.
    pub fn add(&self, event: &serde_json::Value) {
        let text = |path: &str| event.pointer(path).and_then(|x| x.as_str());
        let (Some(who), Some(title)) = (text("/user_name"), text("/reward/title")) else {
            return;
        };
        if let Ok(mut w) = self.waiting.lock() {
            if w.len() >= Self::MAX {
                w.pop_front();
            }
            w.push_back((Instant::now(), format!("{}\n", serde_json::json!({ "bought": title, "who": who }))));
        }
    }

    fn next(&self) -> Option<String> {
        let mut w = self.waiting.lock().ok()?;
        while let Some((at, line)) = w.pop_front() {
            if at.elapsed() < Self::KEEP {
                return Some(line);
            }
        }
        None
    }
}

/// What the settings and the sending thread share.
#[derive(Default)]
pub struct Sender {
    /// The stream PC's name or IP address; empty: off.
    address: Mutex<String>,
    state: Mutex<State>,
}

impl Sender {
    pub fn set_address(&self, address: &str) {
        if let Ok(mut a) = self.address.lock()
            && *a != address.trim()
        {
            address.trim().clone_into(&mut a);
        }
    }

    fn address(&self) -> String {
        self.address.lock().map(|a| a.clone()).unwrap_or_default()
    }

    pub fn state(&self) -> State {
        self.state.lock().map(|s| *s).unwrap_or_default()
    }

    fn set(&self, state: State) {
        if let Ok(mut s) = self.state.lock() {
            *s = state;
        }
    }
}

/// The thread ends with the app.
pub fn spawn(address: &str, orders: Arc<Orders>) -> Arc<Sender> {
    let sender = Arc::new(Sender::default());
    sender.set_address(address);
    let s = sender.clone();
    let _ = std::thread::Builder::new().name("song".into()).spawn(move || {
        let mut media = Media::new();
        let mut tried: Option<(String, Instant)> = None;
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let address = s.address();
            if address.is_empty() {
                s.set(State::Off);
                continue;
            }
            if let Some((a, t)) = &tried
                && *a == address
                && t.elapsed() < Duration::from_secs(5)
            {
                continue;
            }
            s.set(State::Searching);
            if let Some(stream) = connect(&address) {
                s.set(State::Connected);
                let _ = talk(stream, &mut media, &orders, || s.address() == address);
                s.set(State::Searching);
            }
            tried = Some((address, Instant::now()));
        }
    });
    sender
}

fn connect(address: &str) -> Option<TcpStream> {
    (address, PORT)
        .to_socket_addrs()
        .ok()?
        .find_map(|a| TcpStream::connect_timeout(&a, Duration::from_secs(2)).ok())
}

/// Looks at the song once a second and sends what changed, until the other side is gone or `go_on` says no.
fn talk(mut stream: TcpStream, source: &mut impl Source, orders: &Orders, go_on: impl Fn() -> bool) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(1)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut wanted = false;
    // The last line: the song, and when it was sent.
    let mut sent: Option<(Option<Playing>, Instant)> = None;
    // When this song began here, and the picture sent for it: browsers often give the picture later than the title.
    let mut since = Instant::now();
    let mut cover: Option<Vec<u8>> = None;
    let mut live = None;
    while go_on() {
        let mut got = [0u8; 64];
        match stream.read(&mut got) {
            Ok(0) => return Ok(()),
            Ok(n) => {
                let now = got[..n].iter().rev().find(|b| matches!(b, b'0' | b'1')) == Some(&b'1');
                if now != wanted {
                    wanted = now;
                    sent = None;
                }
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(e) => return Err(e),
        }
        let now = orders.live.load(Ordering::SeqCst);
        if live != Some(now) {
            stream.write_all(format!("{}\n", serde_json::json!({ "orders": now })).as_bytes())?;
            live = Some(now);
        }
        while let Some(order) = orders.next() {
            stream.write_all(order.as_bytes())?;
        }
        if !wanted {
            // An empty line now and then shows that both are still there.
            if sent.as_ref().is_none_or(|(_, t)| t.elapsed() > Duration::from_secs(5)) {
                stream.write_all(b"\n")?;
                sent = Some((None, Instant::now()));
            }
            continue;
        }
        let song = source.song();
        let fresh = match (&sent, &song) {
            (Some((Some(a), _)), Some(b)) => (&a.title, &a.artist) != (&b.title, &b.artist),
            (Some((None, _)), None) => false,
            _ => true,
        };
        if fresh {
            since = Instant::now();
            cover = None;
        }
        let mut picture = None;
        if song.is_some() && since.elapsed() < Duration::from_secs(8) {
            let now = source.cover();
            if now.is_some() && now != cover {
                picture = now.as_deref().and_then(shrink);
                cover = now;
            }
        }
        let due = fresh || picture.is_some() || sent.as_ref().is_none_or(|(old, t)| moved(old, &song, t.elapsed()));
        if due {
            stream.write_all(line(song.as_ref(), fresh, picture.as_deref()).as_bytes())?;
            sent = Some((song, Instant::now()));
        }
    }
    Ok(())
}

/// The place in the song isn't where it should be by now, the length became known, or it's time for a sign of life.
fn moved(old: &Option<Playing>, new: &Option<Playing>, passed: Duration) -> bool {
    let jumped = match (old, new) {
        (Some(a), Some(b)) => (a.at + passed.as_secs_f64() - b.at).abs() > 1.5 || (a.length - b.length).abs() > 0.5,
        _ => false,
    };
    jumped || passed > Duration::from_secs(5)
}

/// `cover` is left out while it stays the same, and is empty when a new song has none (yet).
fn line(song: Option<&Playing>, fresh: bool, cover: Option<&[u8]>) -> String {
    let mut v = match song {
        Some(s) => serde_json::json!({ "playing": true, "title": s.title, "artist": s.artist, "at": s.at, "length": s.length }),
        None => serde_json::json!({ "playing": false }),
    };
    if song.is_some() && (fresh || cover.is_some()) {
        v["cover"] = base64::engine::general_purpose::STANDARD.encode(cover.unwrap_or_default()).into();
    }
    format!("{v}\n")
}

/// The picture as a small square JPEG.
fn shrink(file: &[u8]) -> Option<Vec<u8>> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(file)).with_guessed_format().ok()?;
    // A web page chose this picture: a huge one isn't worth the memory.
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(64 << 20);
    reader.limits(limits);
    let picture = reader.decode().ok()?;
    let (w, h) = (picture.width(), picture.height());
    let side = w.min(h);
    if side == 0 {
        return None;
    }
    let square = picture
        .crop_imm((w - side) / 2, (h - side) / 2, side, side)
        .resize_exact(COVER, COVER, image::imageops::FilterType::Triangle)
        .into_rgb8();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 88)
        .encode_image(&square)
        .ok()?;
    Some(out)
}

/// Title and artist as people write them: YouTube gives the video's title and the channel's name.
/// `None`: a page that only plays something and names itself (`www.twitch.tv`), so not music.
pub fn tidy(title: &str, artist: &str) -> Option<(String, String)> {
    let artist = artist.trim();
    if title.trim().is_empty() || is_site(artist) {
        return None;
    }
    let mut name = without_notes(title);
    if name.is_empty() {
        name = title.trim().to_string();
    }
    // A channel made by YouTube itself: its titles are the songs' names alone.
    if let Some(real) = artist.strip_suffix(" - Topic") {
        return Some((name, real.trim().into()));
    }
    for dash in [" - ", " – ", " — "] {
        if let Some((who, what)) = name.split_once(dash)
            && !who.trim().is_empty()
            && !what.trim().is_empty()
        {
            return Some((what.trim().into(), who.trim().into()));
        }
    }
    let artist = artist.strip_suffix("VEVO").filter(|a| !a.is_empty()).unwrap_or(artist);
    Some((name, artist.trim().into()))
}

fn is_site(artist: &str) -> bool {
    let a = artist.to_lowercase();
    let end = a.rsplit_once('.').map(|(_, end)| end);
    a == artist && !a.contains(' ') && matches!(end, Some("com" | "net" | "org" | "tv" | "lt" | "io" | "eu" | "co"))
}

/// Without "(Official Video)", "[4K]" and the like; other brackets stay.
fn without_notes(title: &str) -> String {
    const NOTES: [&str; 14] = [
        "official",
        "video",
        "videoclip",
        "audio",
        "lyric",
        "lyrics",
        "visualizer",
        "visualiser",
        "hd",
        "hq",
        "4k",
        "uhd",
        "mv",
        "m/v",
    ];
    let mut out = String::new();
    let mut rest = title;
    while let Some(open) = rest.find(['(', '[']) {
        let close = if rest[open..].starts_with('(') { ')' } else { ']' };
        let Some(len) = rest[open..].find(close) else { break };
        let inside = rest[open + 1..open + len].to_lowercase();
        out.push_str(&rest[..open]);
        if !inside.split_whitespace().any(|w| NOTES.contains(&w)) {
            out.push_str(&rest[open..=open + len]);
        }
        rest = &rest[open + len + 1..];
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    use super::*;

    fn tidied(title: &str, artist: &str) -> Option<(String, String)> {
        tidy(title, artist)
    }

    #[test]
    fn tidies_youtube_titles() {
        let pair = |a: &str, b: &str| Some((a.to_string(), b.to_string()));
        assert_eq!(tidied("Band - Song (Official Video)", "BandVEVO"), pair("Song", "Band"));
        assert_eq!(tidied("Band – Song [4K] (Live)", "Some Channel"), pair("Song (Live)", "Band"));
        assert_eq!(tidied("Song - Remastered", "Band - Topic"), pair("Song - Remastered", "Band"));
        assert_eq!(tidied("Song (Official Lyric Video)", "BandVEVO"), pair("Song", "Band"));
        assert_eq!(tidied("Ąžuolas (feat. Kitas)", "Šokėjai"), pair("Ąžuolas (feat. Kitas)", "Šokėjai"));
        assert_eq!(tidied("(Official Video)", "Band"), pair("(Official Video)", "Band"));
        assert_eq!(tidied("Song (no end", "Band"), pair("Song (no end", "Band"));
    }

    #[test]
    fn sites_are_not_artists() {
        assert_eq!(tidied("GMark - Twitch", "www.twitch.tv"), None);
        assert_eq!(tidied("", "Band"), None);
        assert!(tidied("Song", "will.i.am").is_some());
    }

    struct Made(Option<Playing>);

    impl Source for Made {
        fn song(&mut self) -> Option<Playing> {
            self.0.clone()
        }
        fn cover(&mut self) -> Option<Vec<u8>> {
            let mut out = std::io::Cursor::new(Vec::new());
            image::RgbImage::from_pixel(320, 180, image::Rgb([200, 20, 20]))
                .write_to(&mut out, image::ImageFormat::Png)
                .ok()?;
            Some(out.into_inner())
        }
    }

    /// Nothing is told until the scene is open; then the whole song once.
    #[test]
    fn sends_only_when_wanted() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (mut mac, _) = listener.accept().unwrap();
        let song = Playing {
            title: "Song".into(),
            artist: "Band".into(),
            at: 10.0,
            length: 200.0,
        };
        let worker = std::thread::spawn(move || talk(stream, &mut Made(Some(song)), &Orders::default(), || true));
        let mut lines = BufReader::new(mac.try_clone().unwrap()).lines();
        assert_eq!(lines.next().unwrap().unwrap(), r#"{"orders":false}"#);
        assert_eq!(lines.next().unwrap().unwrap(), "");
        mac.write_all(b"1").unwrap();
        let v: serde_json::Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
        assert_eq!(
            (v["title"].as_str(), v["artist"].as_str(), v["at"].as_f64()),
            (Some("Song"), Some("Band"), Some(10.0))
        );
        let jpeg = base64::engine::general_purpose::STANDARD
            .decode(v["cover"].as_str().unwrap())
            .unwrap();
        assert_eq!(image::load_from_memory(&jpeg).unwrap().width(), COVER);
        drop(lines);
        mac.shutdown(std::net::Shutdown::Both).unwrap();
        drop(mac);
        let _ = worker.join().unwrap();
    }

    /// Purchases go out also while the scene is closed, each once.
    #[test]
    fn sends_what_was_bought() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (mac, _) = listener.accept().unwrap();
        let orders = Orders::default();
        orders.live.store(true, Ordering::SeqCst);
        orders.add(&serde_json::json!({ "user_name": "Jonas", "reward": { "title": "Šok / Dance" } }));
        orders.add(&serde_json::json!({ "user_name": "no reward" }));
        let worker = std::thread::spawn(move || talk(stream, &mut Made(None), &orders, || true));
        let mut lines = BufReader::new(mac.try_clone().unwrap()).lines();
        assert_eq!(lines.next().unwrap().unwrap(), r#"{"orders":true}"#);
        let v: serde_json::Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
        assert_eq!(v, serde_json::json!({ "bought": "Šok / Dance", "who": "Jonas" }));
        assert_eq!(lines.next().unwrap().unwrap(), "");
        drop(lines);
        mac.shutdown(std::net::Shutdown::Both).unwrap();
        drop(mac);
        let _ = worker.join().unwrap();
    }

    #[test]
    fn a_huge_cover_is_left_out() {
        let mut out = std::io::Cursor::new(Vec::new());
        image::GrayImage::new(5000, 10).write_to(&mut out, image::ImageFormat::Png).unwrap();
        assert!(shrink(&out.into_inner()).is_none());
        assert!(shrink(b"no picture").is_none());
    }

    #[test]
    fn notices_a_jump() {
        let at = |at| {
            Some(Playing {
                at,
                length: 100.0,
                ..Default::default()
            })
        };
        let two = Duration::from_secs(2);
        assert!(!moved(&at(10.0), &at(12.1), two));
        assert!(moved(&at(10.0), &at(60.0), two));
        assert!(moved(&at(10.0), &at(16.0), Duration::from_secs(6)));
    }
}
