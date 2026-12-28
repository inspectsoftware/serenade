#![forbid(unsafe_code)]

mod backup;
mod core;
mod decks;
mod finder;
mod helper;
mod listener;
mod player;
mod saving;
mod slot;
#[cfg(test)]
mod tests;

pub use finder::windows_network;
pub use helper::{Link, StartHelper, helper_beside_this_app};
pub use listener::{Listener, Pass};
pub use player::{Command, Message, Now, Parts, Player, Position, View};
pub use saving::{OnlineShelves, Order, Pause, Saver, SaverParts, SavingView, Shelves, SongMark};
