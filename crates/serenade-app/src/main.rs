#![forbid(unsafe_code)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod arrangement;
mod catalogue;
mod connections;
mod covers;
mod crash;
mod desk;
mod downloads;
mod frame;
mod from_youtube;
mod household;
mod keys;
mod main_window;
mod menus;
mod notices;
mod playing;
mod playing_cover;
mod preferences;
mod registry;
mod router;
mod singing;
mod songbook;
mod start;
mod system;
#[cfg(test)]
mod tests;
mod texts;
mod theme;
mod ui;
mod updates;
mod views;
mod window_memory;
#[cfg(feature = "workbench")]
mod workbench;

use std::process::ExitCode;

fn main() -> ExitCode {
    match start::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "the app cannot start");
            start::tell_failure(&*error);
            ExitCode::FAILURE
        }
    }
}
