mod reports;

use std::{
    fmt::Write as _,
    fs::{self, File},
    io::{self, Write as _},
    panic::{self, PanicHookInfo},
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc::sync_channel},
    thread,
    time::Duration,
};

use jiff::Timestamp;
use serenade_core::{brand, log, settings::SettingsText};
use serenade_win::{CodePlace, NativeCrash};

use self::reports::ERROR;
pub use self::reports::{Kind, Report, Reports};

const HIDDEN: &str = "***";
const ENDS_THE_APP: [&str; 4] = [
    "main",
    "serenade-engine",
    "serenade-speaker",
    "VSyncProvider",
];
const FROM_THE_COMPILER: [&str; 2] = [
    "panic in a function that cannot unwind",
    "panic in a destructor during cleanup",
];
const REPORTER: &str = "serenade-report";
const LONGEST_REPORT: Duration = Duration::from_secs(2);
const EXIT_CODE: u32 = 101;
/// How Windows sees a panic that nothing catches.
const PANIC_CODE: u32 = 0xE06D_7363;

struct Witness {
    reports: Reports,
    settings: PathBuf,
    last_fault: Mutex<Option<Incident>>,
}

#[derive(Clone)]
struct Incident {
    kind: Kind,
    error: String,
    place: String,
    thread: String,
    stack: Vec<CodePlace>,
}

/// Writes a report on this computer about every crash from now on.
pub fn watch(reports: Reports, settings: PathBuf) {
    let witness = Arc::new(Witness {
        reports,
        settings,
        last_fault: Mutex::default(),
    });
    let usual = panic::take_hook();
    panic::set_hook(Box::new({
        let witness = witness.clone();
        move |panic| {
            usual(panic);
            witness.panicked(panic);
        }
    }));
    let watching = serenade_win::watch_for_crashes(move |crash| witness.crashed(crash));
    if let Err(error) = watching {
        tracing::warn!(%error, "crashes outside of Rust will not be reported");
    }
}

impl Witness {
    fn panicked(&self, panic: &PanicHookInfo) {
        let thread = thread::current();
        let thread = thread.name().unwrap_or("unnamed");
        if thread == REPORTER {
            return;
        }
        let message = panic.payload_as_str().unwrap_or("no message");
        let kind = if ENDS_THE_APP.contains(&thread) || FROM_THE_COMPILER.contains(&message) {
            Kind::Crash
        } else {
            Kind::Fault
        };
        let place = panic.location().map(ToString::to_string);
        let incident = Incident {
            kind,
            error: without_quotes(message),
            place: place.unwrap_or_default(),
            thread: thread.to_owned(),
            stack: serenade_win::stack(),
        };
        self.report(incident.clone());
        match kind {
            Kind::Crash => serenade_win::end_now(EXIT_CODE),
            Kind::Fault => *self.last_fault() = Some(incident),
        }
    }

    fn crashed(&self, NativeCrash { code, place }: NativeCrash) {
        let uncaught = self.last_fault().take().filter(|_| code == PANIC_CODE);
        if let Some(fault) = uncaught {
            let kind = Kind::Crash;
            return self.report(Incident { kind, ..fault });
        }
        self.report(Incident {
            kind: Kind::Crash,
            error: format!("exception {code:#010X}"),
            place: place.map(|place| shown(&place)).unwrap_or_default(),
            thread: "unknown".to_owned(),
            stack: Vec::new(),
        });
    }

    fn last_fault(&self) -> MutexGuard<'_, Option<Incident>> {
        self.last_fault
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn report(&self, incident: Incident) {
        let settings = self.settings.clone();
        let _ = self.write(&incident, move || details(&settings));
        let Incident { error, place, .. } = incident;
        within_reason(move || tracing::error!(error, place, "something crashed"));
    }

    fn write(
        &self,
        incident: &Incident,
        details: impl FnOnce() -> String + Send + 'static,
    ) -> io::Result<()> {
        let at = Timestamp::now();
        let mut file = self.reports.begin(incident.kind, at)?;
        write_safely(&mut file, &incident.summary(at))?;
        within_reason(move || {
            let _ = write_safely(&mut file, &details());
        });
        Ok(())
    }
}

impl Incident {
    fn summary(&self, at: Timestamp) -> String {
        let outcome = match self.kind {
            Kind::Crash => "The app ended.",
            Kind::Fault => "The app went on.",
        };
        let mut text = format!(
            "{} {} on Windows {}, {at:.0}\n{outcome}\n{ERROR}{}\nPlace: {}\nThread: {}\n",
            brand::NAME,
            env!("CARGO_PKG_VERSION"),
            serenade_win::windows_version(),
            self.error,
            self.place,
            self.thread,
        );
        if !self.stack.is_empty() {
            text += "\nStack, newest first:\n";
            for place in &self.stack {
                let _ = writeln!(text, "  {}", shown(place));
            }
        }
        text
    }
}

fn details(settings: &PathBuf) -> String {
    let written = fs::read_to_string(settings).unwrap_or_default();
    let settings = SettingsText::parse(&written).unwrap_or_default().settings();
    let settings = serde_json::to_string_pretty(&settings.without_names()).unwrap_or_default();
    let lines = log::recent().join("\n");
    format!("\nSettings:\n{settings}\n\nLast lines of the log:\n{lines}\n")
}

fn write_safely(file: &mut File, text: &str) -> io::Result<()> {
    let safe = log::hide_person(&log::redact(text));
    file.write_all(safe.as_bytes())?;
    file.sync_data()
}

/// Works on a thread that may crash or hang, because the one that crashed may hold anything.
fn within_reason(work: impl FnOnce() + Send + 'static) {
    let (done, waiting) = sync_channel(1);
    let working = thread::Builder::new()
        .name(REPORTER.to_owned())
        .spawn(move || {
            work();
            let _ = done.send(());
        });
    if working.is_ok() {
        let _ = waiting.recv_timeout(LONGEST_REPORT);
    }
}

fn shown(place: &CodePlace) -> String {
    format!("{}+{:#x}", place.module, place.offset)
}

/// Hides what a message quotes. Rust's own messages quote the text they stumbled over, which can
/// be a title.
fn without_quotes(message: &str) -> String {
    let (message, end) = match message.split_once(" of `") {
        Some((before, _)) => (before, format!(" of {HIDDEN}")),
        None => (message, String::new()),
    };
    let mut safe = String::with_capacity(message.len());
    let (mut is_quoted, mut is_escaped) = (false, false);
    for letter in message.chars() {
        let is_quote = letter == '"' && !is_escaped;
        is_escaped = letter == '\\' && !is_escaped;
        if is_quote {
            is_quoted = !is_quoted;
            if is_quoted {
                safe += HIDDEN;
            }
        } else if !is_quoted {
            safe.push(if letter == '\n' { ' ' } else { letter });
        }
    }
    safe + &end
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const PLANTED: &str = "planted";

    fn witness() -> (tempfile::TempDir, Witness) {
        let folder = tempfile::tempdir().unwrap();
        let witness = Witness {
            reports: Reports::in_folder(folder.path().join("crashes")),
            settings: folder.path().join("settings.json"),
            last_fault: Mutex::default(),
        };
        (folder, witness)
    }

    fn incident(error: &str) -> Incident {
        Incident {
            kind: Kind::Crash,
            error: without_quotes(error),
            place: format!("C:\\Users\\{PLANTED}\\code\\main.rs:1:2"),
            thread: "main".to_owned(),
            stack: serenade_win::stack(),
        }
    }

    #[test]
    fn a_report_tells_what_happened_and_nothing_personal() {
        let (_folder, witness) = witness();
        let settings = json!({
            "output_device": PLANTED,
            "hidden_shelves": [PLANTED],
            "crossfade_seconds": 7,
        });
        fs::write(&witness.settings, settings.to_string()).unwrap();
        let error = format!(
            "https://rr1.googlevideo.com/{PLANTED}?ip={PLANTED} SAPISID={PLANTED} \
             {PLANTED}@example.com: \"{PLANTED}\""
        );
        witness.report(incident(&error));
        let text = witness.reports.unread().unwrap().text;
        assert!(!text.contains(PLANTED), "{text}");
        for part in [
            env!("CARGO_PKG_VERSION"),
            "on Windows 10.0.",
            "The app ended.",
            "rr1.googlevideo.com",
            "main.rs:1:2",
            "Stack, newest first:",
            ".exe+0x",
            "\"crossfade_seconds\": 7",
            "Last lines of the log:",
        ] {
            assert!(text.contains(part), "{part} is missing in {text}");
        }
    }

    #[test]
    fn a_crash_in_the_report_leaves_the_summary() {
        let (_folder, witness) = witness();
        let written = witness.write(&incident("first"), || panic!("as planned"));
        written.unwrap();
        let text = witness.reports.unread().unwrap().text;
        assert!(text.contains("Error: first"), "{text}");
        assert!(!text.contains("Settings"), "{text}");
    }

    #[test]
    fn an_uncaught_panic_is_told_with_its_message() {
        let (_folder, witness) = witness();
        let kind = Kind::Fault;
        *witness.last_fault() = Some(Incident {
            kind,
            ..incident("the cause")
        });
        let crash = |code| NativeCrash { code, place: None };
        witness.crashed(crash(PANIC_CODE));
        let text = witness.reports.unread().unwrap().text;
        assert!(text.contains("Error: the cause"), "{text}");
        assert!(text.contains("The app ended."), "{text}");
        witness.crashed(crash(0xC000_0005));
        let text = witness.reports.unread().unwrap().text;
        assert!(text.contains("Error: exception 0xC0000005"), "{text}");
    }

    #[test]
    fn messages_do_not_quote_titles() {
        for (message, safe) in [
            (
                "index out of bounds: the len is 3",
                "index out of bounds: the len is 3",
            ),
            (
                "byte index 5 is not a char boundary; it is inside 'é' (bytes 4..6) of `A title`",
                "byte index 5 is not a char boundary; it is inside 'é' (bytes 4..6) of ***",
            ),
            (
                "called `Result::unwrap()` on an `Err` value: Song(\"A \\\"title\\\"\", 4)",
                "called `Result::unwrap()` on an `Err` value: Song(***, 4)",
            ),
            ("left: \"a\"\nright: \"b", "left: *** right: ***"),
        ] {
            assert_eq!(without_quotes(message), safe);
        }
    }
}
