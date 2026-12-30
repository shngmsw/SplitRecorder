//! The only code that uses the network. It gets two things, and only when asked: the model for
//! transcripts, and a newer version of the app. It sends nothing about the user or the takes.

mod fetch;
pub mod model;
pub mod update;

use std::sync::atomic::AtomicBool;

pub use fetch::{Download, FetchError};

/// What others see of the work while it goes on.
pub struct Watcher<'a> {
    pub progress: &'a dyn Fn(Progress),
    pub stop: &'a AtomicBool,
}

/// Each from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Progress {
    Downloading(f32),
    Unpacking(f32),
}
