//! Main entry point for the Shark file manager application.

use shark::SharkApp;
use std::path::PathBuf;

fn main() {
    let _ = env_logger::try_init();
    let args: Vec<PathBuf> = std::env::args().skip(1).map(PathBuf::from).collect();
    SharkApp::run_paths(args);
}
