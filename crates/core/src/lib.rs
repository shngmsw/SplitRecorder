//! Everything about a recording except the sound card: clocks, alignment, files, and the
//! recorder threads. Nothing here may depend on an operating system audio API.

pub mod align;
pub mod apps;
pub mod check;
pub mod convert;
pub mod demo;
pub mod file;
pub mod mix;
pub mod play;
pub mod player;
pub mod recorder;
mod resample;
pub mod saved;
pub mod sound;
pub mod speech;
pub mod speed;
pub mod take;
pub mod time;
mod track;
pub mod transcript;
mod wav;

pub use track::Track;
