//! User interface module for Shark GPUI.

mod spring;
mod text_field;
pub(crate) mod prompt;
mod updater;
pub mod window;

pub use window::{MainWindow, SortBy, ViewMode};
