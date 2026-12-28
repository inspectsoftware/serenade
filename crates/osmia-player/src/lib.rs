#![forbid(unsafe_code)]

mod core;
mod finder;
mod player;
mod slot;
#[cfg(test)]
mod tests;

pub use finder::windows_network;
pub use player::{Command, Message, Now, Parts, Player, Position, View};
