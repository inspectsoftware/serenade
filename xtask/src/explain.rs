use std::{collections::HashMap, fs, path::PathBuf};

use clap::Args;
use serenade_win::Symbols;
use tempfile::TempDir;

use crate::{Failure, package::unzip};

const PLACE: &str = ".exe+0x";

#[derive(Args)]
pub struct Wishes {
    /// The text of a crash report
    report: PathBuf,
    /// The symbols zip that belongs to the version in the report
    #[arg(long)]
    symbols: PathBuf,
}

/// Puts functions and lines beside the places in a crash report.
pub fn run(wishes: &Wishes) -> Result<(), Failure> {
    let folder = TempDir::new()?;
    unzip(&wishes.symbols, folder.path())?;
    let report = fs::read_to_string(&wishes.report)?;
    let mut lines: HashMap<(&str, usize), Vec<String>> = HashMap::new();
    let mut places: Vec<_> = report.lines().filter_map(place).collect();
    places.sort_unstable();
    for of_program in places.chunk_by(|one, other| one.0 == other.0) {
        let (program, _) = of_program[0];
        let pdb = format!("Serenade/{}.pdb", program.replace('-', "_"));
        let symbols = Symbols::read(&folder.path().join(pdb))?;
        for &(program, offset) in of_program {
            let found = symbols.at(offset).iter().map(ToString::to_string).collect();
            lines.insert((program, offset), found);
        }
    }
    for line in report.lines() {
        println!("{line}");
        for found in place(line)
            .and_then(|place| lines.get(&place))
            .into_iter()
            .flatten()
        {
            println!("        {found}");
        }
    }
    Ok(())
}

fn place(line: &str) -> Option<(&str, usize)> {
    let (before, after) = line.split_once(PLACE)?;
    let program = before.rsplit([' ', '`']).next()?;
    let digits = after
        .split(|letter: char| !letter.is_ascii_hexdigit())
        .next()?;
    Some((program, usize::from_str_radix(digits, 16).ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_are_found_in_every_line_of_a_report() {
        assert_eq!(place("  serenade.exe+0x1f40"), Some(("serenade", 0x1f40)));
        let native = "0xc0000005 at `serenade-web.exe+0x2a`.";
        assert_eq!(place(native), Some(("serenade-web", 0x2a)));
        assert_eq!(place("ntdll.dll+0x1"), None);
        assert_eq!(place("Serenade 1.0.0"), None);
    }
}
