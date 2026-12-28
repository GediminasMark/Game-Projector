//! What Twitch tells us, for the in-game box and the control window: recent chat messages, the
//! viewer count and who is in the chat. Platform-independent.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::Value;

/// Messages kept (older ones are forgotten).
const KEEP: usize = 50;
/// Longest message shown, in characters.
const MAX_CHARS: usize = 200;

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub at: Instant,
    pub name: String,
    /// The chatter's colour, made readable on a dark background.
    pub color: [u8; 3],
    pub text: String,
}

#[derive(Default)]
struct State {
    lines: VecDeque<Line>,
    /// `None`: not live (or not known).
    viewers: Option<u64>,
    /// Signed-in people connected to the chat, without the owner.
    people: Vec<String>,
}

#[derive(Default)]
pub struct Feed {
    state: Mutex<State>,
}

impl Feed {
    pub fn push(&self, line: Line) {
        if let Ok(mut s) = self.state.lock() {
            if s.lines.len() >= KEEP {
                s.lines.pop_front();
            }
            s.lines.push_back(line);
        }
    }

    pub fn set_viewers(&self, viewers: Option<u64>) {
        if let Ok(mut s) = self.state.lock() {
            s.viewers = viewers;
        }
    }

    pub fn set_people(&self, people: Vec<String>) {
        if let Ok(mut s) = self.state.lock() {
            s.people = people;
        }
    }

    /// Signed out or stopped: nothing here is current any more.
    pub fn clear(&self) {
        if let Ok(mut s) = self.state.lock() {
            *s = State::default();
        }
    }

    /// The last `max` messages not older than `secs`, oldest first.
    pub fn recent(&self, secs: u32, max: usize) -> Vec<Line> {
        let Ok(s) = self.state.lock() else { return Vec::new() };
        let age = Duration::from_secs(secs.into());
        let mut out: Vec<Line> = s
            .lines
            .iter()
            .rev()
            .take_while(|l| l.at.elapsed() < age)
            .take(max)
            .cloned()
            .collect();
        out.reverse();
        out
    }

    pub fn is_live(&self) -> bool {
        self.state.lock().is_ok_and(|s| s.viewers.is_some())
    }

    /// e.g. `LIVE · žiūri 23 · chat'e 5`.
    pub fn summary(&self) -> String {
        let Ok(s) = self.state.lock() else { return String::new() };
        let live = match s.viewers {
            Some(n) => format!("LIVE · žiūri {n}"),
            None => "Ne eteryje".into(),
        };
        format!("{live} · chat'e {}", s.people.len())
    }

    /// The first `max` people in the chat, e.g. `ana, jonas +3`; empty when nobody is there.
    pub fn people(&self, max: usize) -> String {
        let Ok(s) = self.state.lock() else { return String::new() };
        let mut out = s.people.iter().take(max).cloned().collect::<Vec<_>>().join(", ");
        if s.people.len() > max {
            out.push_str(&format!(" +{}", s.people.len() - max));
        }
        out
    }
}

/// A `channel.chat.message` event as a line.
pub fn from_event(e: &Value) -> Option<Line> {
    let name = e.get("chatter_user_name")?.as_str()?;
    let text = e.pointer("/message/text")?.as_str()?;
    let color = e.get("color").and_then(|c| c.as_str()).unwrap_or_default();
    Some(line(name, color, text))
}

/// `color`: `#RRGGBB`, or empty when the chatter never picked one.
pub fn line(name: &str, color: &str, text: &str) -> Line {
    // One line, without control characters.
    let clean = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut text: String = clean.chars().take(MAX_CHARS).collect();
    if clean.chars().count() > MAX_CHARS {
        text.push('…');
    }
    Line {
        at: Instant::now(),
        name: name.into(),
        color: readable(color),
        text,
    }
}

fn readable(color: &str) -> [u8; 3] {
    let hex = color
        .strip_prefix('#')
        .filter(|h| h.len() == 6)
        .and_then(|h| u32::from_str_radix(h, 16).ok());
    let Some(hex) = hex else { return [0xB0, 0x90, 0xFF] };
    let mut rgb = [(hex >> 16) as u8, (hex >> 8) as u8, hex as u8];
    // Dark names (Twitch's default blue is one) move towards white until they can be read.
    while (u32::from(rgb[0]) * 3 + u32::from(rgb[1]) * 6 + u32::from(rgb[2])) / 10 < 120 {
        rgb = rgb.map(|c| c + (255 - c).div_ceil(8));
    }
    rgb
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn event_becomes_a_line() {
        let l = from_event(&json!({
            "chatter_user_name": "Jonas",
            "color": "#FFFFFF",
            "message": { "text": "labas\n  visiems" },
        }))
        .unwrap();
        assert_eq!((l.name.as_str(), l.text.as_str(), l.color), ("Jonas", "labas visiems", [255; 3]));
        assert!(from_event(&json!({ "message": { "text": "x" } })).is_none());
    }

    #[test]
    fn long_messages_are_cut_on_characters() {
        let l = line("a", "", &"ž".repeat(500));
        assert_eq!(l.text.chars().count(), MAX_CHARS + 1);
    }

    #[test]
    fn dark_colours_become_readable() {
        assert_ne!(readable("#000000"), [0, 0, 0]);
        assert_ne!(readable("#0000FF"), [0, 0, 255]);
        assert_eq!(readable("#00FF7F"), [0, 255, 127]);
        assert_eq!(readable("#ąč"), readable(""));
    }

    #[test]
    fn recent_keeps_the_newest_and_drops_old() {
        let f = Feed::default();
        for i in 0..60 {
            f.push(line("a", "", &i.to_string()));
        }
        let texts: Vec<_> = f.recent(20, 3).into_iter().map(|l| l.text).collect();
        assert_eq!(texts, ["57", "58", "59"]);
        assert_eq!(f.recent(20, 100).len(), KEEP);
        assert!(f.recent(0, 3).is_empty());
    }

    #[test]
    fn people_and_summary() {
        let f = Feed::default();
        assert_eq!(f.people(2), "");
        f.set_people(vec!["a".into(), "b".into(), "c".into()]);
        assert_eq!(f.people(2), "a, b +1");
        assert_eq!(f.summary(), "Ne eteryje · chat'e 3");
        f.set_viewers(Some(23));
        assert_eq!(f.summary(), "LIVE · žiūri 23 · chat'e 3");
        f.clear();
        assert_eq!(f.summary(), "Ne eteryje · chat'e 0");
    }
}
