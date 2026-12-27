//! macOS preview of the control window: no tray icon (minimising goes to the Dock).

use std::sync::Arc;

use crate::shared::Shared;

pub struct Tray;

pub fn spawn(_shared: Arc<Shared>) -> Option<Tray> {
    None
}
