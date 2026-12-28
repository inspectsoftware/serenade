#![forbid(unsafe_code)]

mod backup;
mod core;
mod decks;
mod finder;
mod helper;
mod player;
mod slot;
#[cfg(test)]
mod tests;

pub use finder::windows_network;
pub use helper::{Link, StartHelper, helper_beside_this_app};
pub use player::{Command, Message, Now, Parts, Player, Position, View};
