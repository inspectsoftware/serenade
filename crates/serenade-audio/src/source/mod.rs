mod file;
mod hls;
mod padding;
mod pieces;

use std::io;

pub use padding::frames_to_drop_at_the_end;
pub use pieces::{NoData, Pieces, Stop};

fn no_data(why: NoData) -> io::Error {
    io::Error::other(why)
}
