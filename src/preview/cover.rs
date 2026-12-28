//! macOS preview of the control window: nothing is shown on the output.

use std::path::PathBuf;

use crate::shared::Monitor;

pub struct Cover;

impl Cover {
    pub fn failed(&self) -> bool {
        false
    }
}

pub fn spawn(_monitor: &Monitor, _picture: Option<PathBuf>) -> Option<Cover> {
    None
}
