//! Alerts: what the Twitch client produces and the overlay shows, one at a time, in order.

use std::collections::VecDeque;
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Follow,
    Sub,
    Gift,
    Cheer,
    Raid,
    Points,
    Test,
}

impl Kind {
    /// Accent colour (r, g, b, 0..1).
    pub fn color(self) -> (f32, f32, f32) {
        let hex: u32 = match self {
            Kind::Follow => 0x1E88E5,
            Kind::Sub => 0x9B59B6,
            Kind::Gift => 0xE84393,
            Kind::Cheer => 0xF39C12,
            Kind::Raid => 0xE74C3C,
            Kind::Points => 0x16A085,
            Kind::Test => 0x7F8C8D,
        };
        (
            ((hex >> 16) & 0xFF) as f32 / 255.0,
            ((hex >> 8) & 0xFF) as f32 / 255.0,
            (hex & 0xFF) as f32 / 255.0,
        )
    }
}

#[derive(Clone, Debug)]
pub struct Alert {
    pub kind: Kind,
    /// Who (big line).
    pub name: String,
    /// What they did (second line).
    pub action: String,
    /// Their message, if any (small, wraps).
    pub message: Option<String>,
}

/// Waiting alerts. The Twitch thread pushes, the projector pops.
#[derive(Default)]
pub struct Queue {
    items: Mutex<VecDeque<Alert>>,
}

/// A burst (a big gift bomb, a reconnect) never queues more than this.
const MAX_WAITING: usize = 50;

impl Queue {
    pub fn push(&self, alert: Alert) {
        if let Ok(mut q) = self.items.lock() {
            if q.len() >= MAX_WAITING {
                q.pop_front();
            }
            q.push_back(alert);
        }
    }

    pub fn pop(&self) -> Option<Alert> {
        self.items.lock().ok()?.pop_front()
    }

    pub fn clear(&self) {
        if let Ok(mut q) = self.items.lock() {
            q.clear();
        }
    }

    pub fn len(&self) -> usize {
        self.items.lock().map(|q| q.len()).unwrap_or(0)
    }
}

fn tier(t: &str) -> &'static str {
    match t {
        "2000" => "Tier 2",
        "3000" => "Tier 3",
        _ => "Tier 1",
    }
}

fn str_of<'a>(v: &'a serde_json::Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(|x| x.as_str()).filter(|s| !s.is_empty())
}

fn num_of(v: &serde_json::Value, key: &str) -> i64 {
    v.get(key).and_then(|x| x.as_i64()).unwrap_or(0)
}

/// An EventSub notification (`subscription_type`, `event`) as an alert. The texts viewers see are
/// all here, in one place, to change their wording or language.
pub fn from_event(kind: &str, e: &serde_json::Value) -> Option<Alert> {
    let user = str_of(e, "user_name").unwrap_or("Anonymous").to_string();
    let anonymous = e.get("is_anonymous").and_then(|x| x.as_bool()).unwrap_or(false);
    let user_or_anon = if anonymous { "Anonymous".to_string() } else { user.clone() };
    let message = |key: &str| {
        e.get(key)
            .and_then(|m| {
                if m.is_string() {
                    m.as_str()
                } else {
                    m.get("text").and_then(|t| t.as_str())
                }
            })
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
    };
    let alert = match kind {
        "channel.follow" => Alert {
            kind: Kind::Follow,
            name: user,
            action: "New follower!".into(),
            message: None,
        },
        "channel.subscribe" => {
            // Gifted subs arrive once per recipient: the gift event announces them together.
            if e.get("is_gift").and_then(|x| x.as_bool()).unwrap_or(false) {
                return None;
            }
            let t = tier(str_of(e, "tier").unwrap_or("1000"));
            Alert {
                kind: Kind::Sub,
                name: user,
                action: format!("just subscribed! ({t})"),
                message: None,
            }
        }
        "channel.subscription.message" => {
            let months = num_of(e, "cumulative_months");
            let t = tier(str_of(e, "tier").unwrap_or("1000"));
            Alert {
                kind: Kind::Sub,
                name: user,
                action: format!("resubscribed for {months} months! ({t})"),
                message: message("message"),
            }
        }
        "channel.subscription.gift" => {
            let n = num_of(e, "total").max(1);
            let t = tier(str_of(e, "tier").unwrap_or("1000"));
            let subs = if n == 1 { "sub".to_string() } else { format!("{n} subs") };
            Alert {
                kind: Kind::Gift,
                name: user_or_anon,
                action: format!("gifted {subs}! ({t})"),
                message: None,
            }
        }
        "channel.cheer" => {
            let bits = num_of(e, "bits");
            Alert {
                kind: Kind::Cheer,
                name: user_or_anon,
                action: format!("cheered {bits} bits!"),
                message: message("message"),
            }
        }
        "channel.raid" => {
            let from = str_of(e, "from_broadcaster_user_name").unwrap_or("Someone").to_string();
            let viewers = num_of(e, "viewers");
            Alert {
                kind: Kind::Raid,
                name: from,
                action: format!("is raiding with {viewers} viewers!"),
                message: None,
            }
        }
        "channel.channel_points_custom_reward_redemption.add" => {
            let reward = e.get("reward").and_then(|r| str_of(r, "title")).unwrap_or("a reward");
            Alert {
                kind: Kind::Points,
                name: user,
                action: format!("redeemed {reward}"),
                message: message("user_input"),
            }
        }
        _ => return None,
    };
    Some(alert)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn events_become_alerts() {
        let a = from_event("channel.follow", &json!({"user_name": "Gediminas"})).unwrap();
        assert_eq!((a.kind, a.name.as_str()), (Kind::Follow, "Gediminas"));

        let a = from_event(
            "channel.subscription.message",
            &json!({"user_name": "A", "cumulative_months": 7, "tier": "2000", "message": {"text": "hi "}}),
        )
        .unwrap();
        assert_eq!(a.action, "resubscribed for 7 months! (Tier 2)");
        assert_eq!(a.message.as_deref(), Some("hi"));

        assert!(from_event("channel.subscribe", &json!({"user_name": "A", "is_gift": true})).is_none());

        let a = from_event(
            "channel.subscription.gift",
            &json!({"user_name": null, "is_anonymous": true, "total": 5, "tier": "1000"}),
        )
        .unwrap();
        assert_eq!((a.name.as_str(), a.action.as_str()), ("Anonymous", "gifted 5 subs! (Tier 1)"));

        let a = from_event(
            "channel.cheer",
            &json!({"user_name": "B", "is_anonymous": false, "bits": 100, "message": "gg"}),
        )
        .unwrap();
        assert_eq!((a.action.as_str(), a.message.as_deref()), ("cheered 100 bits!", Some("gg")));

        let a = from_event("channel.raid", &json!({"from_broadcaster_user_name": "C", "viewers": 42})).unwrap();
        assert_eq!(a.action, "is raiding with 42 viewers!");

        let a = from_event(
            "channel.channel_points_custom_reward_redemption.add",
            &json!({"user_name": "D", "user_input": "", "reward": {"title": "Hydrate"}}),
        )
        .unwrap();
        assert_eq!((a.action.as_str(), a.message), ("redeemed Hydrate", None));

        assert!(from_event("channel.unknown", &json!({})).is_none());
    }

    #[test]
    fn queue_is_capped() {
        let q = Queue::default();
        for i in 0..60 {
            q.push(Alert {
                kind: Kind::Test,
                name: i.to_string(),
                action: String::new(),
                message: None,
            });
        }
        assert_eq!(q.len(), MAX_WAITING);
        assert_eq!(q.pop().unwrap().name, "10");
    }
}
