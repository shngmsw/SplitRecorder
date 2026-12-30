//! Off Windows the window can be tried, without a notification area or shortcut keys.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{OnEvent, Shortcut, Taken, TrayLook};

pub struct Desktop;

impl Desktop {
    pub fn new(_: OnEvent, _: TrayLook) -> Self {
        Self
    }

    pub fn set_shortcut(&mut self, _: Option<Shortcut>) -> Result<(), Taken> {
        Ok(())
    }

    pub fn set_tray(&mut self, _: bool) {}

    pub fn has_tray(&self) -> bool {
        false
    }

    pub fn set_recording(&mut self, _: bool) {}
}

pub struct KeepAwake;

impl KeepAwake {
    pub fn new() -> Self {
        Self
    }

    pub fn is_granted(&self) -> bool {
        false
    }
}

pub fn is_first_instance(_: &str, _: &OnEvent) -> bool {
    true
}

pub fn choose_folder(_: &Path) -> Option<PathBuf> {
    None
}

pub fn keep_in_background(_: &mut Command) {}
