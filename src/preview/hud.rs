//! macOS preview of the control window: no in-game box (there is no game).

use std::sync::Arc;

use crate::shared::Shared;

pub struct Hud;

pub fn spawn(_shared: Arc<Shared>) -> Option<Hud> {
    None
}
