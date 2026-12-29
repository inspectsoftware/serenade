use std::{fmt, path::Path};

use windows::{
    Win32::{
        Foundation::HANDLE,
        System::Diagnostics::Debug::{
            IMAGEHLP_LINEW64, SYMBOL_INFOW, SYMOPT_LOAD_LINES, SYMOPT_UNDNAME,
            SymAddrIncludeInlineTrace, SymCleanup, SymFromInlineContextW,
            SymGetLineFromInlineContextW, SymInitializeW, SymLoadModuleExW, SymQueryInlineTrace,
            SymSetOptions,
        },
    },
    core::{Error, HSTRING, PCWSTR, PWSTR, Result},
};

/// Windows takes any number here that no other reader in this process uses.
const READER: usize = 1;
const FIRST_ADDRESS: u64 = 0x1_4000_0000;
const LARGEST_PROGRAM: u32 = 0x4000_0000;
const LONGEST_NAME: usize = 1024;

/// The names and lines of a program, read from its .pdb file. A process can have one at a time.
pub struct Symbols {
    reader: HANDLE,
}

/// A function, and the line in it if it is known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeLine {
    pub function: String,
    pub line: Option<(String, u32)>,
}

#[repr(C)]
struct NamedSymbol {
    symbol: SYMBOL_INFOW,
    rest_of_name: [u16; LONGEST_NAME],
}

impl Symbols {
    pub fn read(pdb: &Path) -> Result<Self> {
        let reader = HANDLE(std::ptr::without_provenance_mut(READER));
        let pdb = HSTRING::from(pdb);
        unsafe {
            SymSetOptions(SYMOPT_LOAD_LINES | SYMOPT_UNDNAME);
            SymInitializeW(reader, PCWSTR::null(), false)?;
            let symbols = Self { reader };
            let (first, size) = (FIRST_ADDRESS, LARGEST_PROGRAM);
            let loaded =
                SymLoadModuleExW(reader, None, &pdb, PCWSTR::null(), first, size, None, None);
            if loaded == 0 {
                return Err(Error::from_thread());
            }
            Ok(symbols)
        }
    }

    /// The function at this place of the program, after the ones that the compiler put into it.
    pub fn at(&self, offset: usize) -> Vec<CodeLine> {
        let address = FIRST_ADDRESS + offset as u64;
        let (mut context, mut number) = (0, 0);
        let inside = unsafe {
            let inside = SymAddrIncludeInlineTrace(self.reader, address);
            let (context, number) = (&raw mut context, &raw mut number);
            SymQueryInlineTrace(self.reader, address, 0, address, address, context, number)
                .map_or(0, |()| inside)
        };
        (context..=context + inside)
            .filter_map(|context| {
                Some(CodeLine {
                    function: self.function(address, context)?,
                    line: self.line(address, context),
                })
            })
            .collect()
    }

    fn function(&self, address: u64, context: u32) -> Option<String> {
        let mut named = NamedSymbol {
            symbol: SYMBOL_INFOW {
                SizeOfStruct: size_of::<SYMBOL_INFOW>() as u32,
                MaxNameLen: LONGEST_NAME as u32,
                ..Default::default()
            },
            rest_of_name: [0; LONGEST_NAME],
        };
        unsafe {
            let symbol = (&raw mut named).cast::<SYMBOL_INFOW>();
            SymFromInlineContextW(self.reader, address, context, None, symbol).ok()?;
            let name = (&raw mut (*symbol).Name).cast::<u16>();
            PWSTR(name).to_string().ok()
        }
    }

    fn line(&self, address: u64, context: u32) -> Option<(String, u32)> {
        let mut line = IMAGEHLP_LINEW64 {
            SizeOfStruct: size_of::<IMAGEHLP_LINEW64>() as u32,
            ..Default::default()
        };
        let mut distance = 0;
        unsafe {
            let (distance, line) = (&raw mut distance, &raw mut line);
            SymGetLineFromInlineContextW(self.reader, address, context, None, distance, line)
                .ok()?;
        }
        let file = unsafe { line.FileName.to_string().ok()? };
        Some((file, line.LineNumber))
    }
}

impl Drop for Symbols {
    fn drop(&mut self) {
        let _ = unsafe { SymCleanup(self.reader) };
    }
}

impl fmt::Display for CodeLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.line {
            Some((file, line)) => write!(f, "{} ({file}:{line})", self.function),
            None => f.write_str(&self.function),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::env;

    use super::*;
    use crate::stack;

    #[test]
    fn places_in_the_stack_lead_to_their_lines() {
        let pdb = env::current_exe().unwrap().with_extension("pdb");
        let symbols = Symbols::read(&pdb).unwrap();
        let places = stack().into_iter().take(2);
        let lines: Vec<_> = places
            .flat_map(|place| symbols.at(place.offset - 1))
            .collect();
        let is_here = |line: &CodeLine| line.function.contains("places_in_the_stack");
        let here = lines.iter().find(|line| is_here(line)).unwrap();
        assert!(here.to_string().contains("symbols.rs:"), "{here}");
    }
}
