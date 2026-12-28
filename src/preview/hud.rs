//! macOS preview of the control window: no in-game box (there is no game).

use std::sync::Arc;

use crate::shared::Shared;
use crate::twitch::Twitch;

pub struct Hud;

pub fn spawn(_shared: Arc<Shared>, _twitch: Arc<Twitch>) -> Option<Hud> {
    None
}
