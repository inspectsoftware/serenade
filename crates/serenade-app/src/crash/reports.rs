use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use jiff::{Timestamp, civil::DateTime, tz::TimeZone};
use serenade_core::brand;
use url::Url;

pub const ERROR: &str = "Error: ";

const MOST_REPORTS: usize = 10;
const TIME: &str = "%Y-%m-%d %H.%M.%S.%3f";
const ENDING: &str = ".txt";
const READ: &str = "read";
const IN_A_ROW: Duration = Duration::from_mins(1);
const LONGEST_TITLE: usize = 100;
const LONGEST_ADDRESS: usize = 7_500;
const FORM: &str = "crash.yml";
const CUT: &str = "The whole report is in the clipboard. Please paste it here.\n";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The app ended.
    Crash,
    /// Only a part of the app stopped.
    Fault,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    name: String,
    pub text: String,
}

/// The crash reports on this computer.
#[derive(Clone, Debug)]
pub struct Reports {
    folder: PathBuf,
}

impl Kind {
    fn prefix(self) -> &'static str {
        match self {
            Self::Crash => "crash ",
            Self::Fault => "fault ",
        }
    }
}

impl Reports {
    pub fn in_folder(folder: PathBuf) -> Self {
        Self { folder }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Opens the file of a new report and removes the oldest ones.
    pub fn begin(&self, kind: Kind, at: Timestamp) -> io::Result<File> {
        fs::create_dir_all(&self.folder)?;
        for name in self.newest_first().skip(MOST_REPORTS - 1) {
            let _ = fs::remove_file(self.folder.join(name));
        }
        let name = format!("{}{}{ENDING}", kind.prefix(), at.strftime(TIME));
        let path = self.folder.join(name);
        File::options().create(true).append(true).open(path)
    }

    pub fn newest(&self) -> Option<Report> {
        let name = self.newest_first().next()?;
        self.read(name)
    }

    /// The report of the last crash, until somebody was told about it.
    pub fn unread(&self) -> Option<Report> {
        self.read(self.unread_name()?)
    }

    pub fn mark_read(&self) {
        if let Some(name) = self.unread_name()
            && let Err(error) = fs::write(self.folder.join(READ), name)
        {
            tracing::warn!(%error, "a crash will be told twice");
        }
    }

    /// Whether the app crashed twice within a minute since somebody was told about it.
    pub fn crashes_in_a_row(&self) -> bool {
        if self.unread_name().is_none() {
            return false;
        }
        let mut times = self.crashes().filter_map(|name| time_of(&name));
        let (Some(last), Some(before)) = (times.next(), times.next()) else {
            return false;
        };
        Duration::try_from(last.duration_since(before)).is_ok_and(|between| between <= IN_A_ROW)
    }

    fn unread_name(&self) -> Option<String> {
        let read = fs::read_to_string(self.folder.join(READ)).unwrap_or_default();
        self.crashes().next().filter(|name| *name != read)
    }

    fn crashes(&self) -> impl Iterator<Item = String> + use<> {
        let names = self.newest_first();
        names.filter(|name| name.starts_with(Kind::Crash.prefix()))
    }

    fn newest_first(&self) -> impl Iterator<Item = String> + use<> {
        let files = fs::read_dir(&self.folder).into_iter().flatten().flatten();
        let names = files.filter_map(|file| file.file_name().into_string().ok());
        let mut reports: Vec<_> = names
            .filter_map(|name| Some((time_of(&name)?, name)))
            .collect();
        reports.sort_unstable();
        reports.into_iter().rev().map(|(_, name)| name)
    }

    fn read(&self, name: String) -> Option<Report> {
        let bytes = fs::read(self.folder.join(&name)).ok()?;
        let text = String::from_utf8_lossy(&bytes).into_owned();
        Some(Report { name, text })
    }
}

impl Report {
    /// Where a new issue on GitHub begins with this report, as much of it as an address holds.
    pub fn issue(&self) -> Option<Url> {
        let error = self.text.lines().find_map(|line| line.strip_prefix(ERROR));
        let title: String = error
            .unwrap_or("Crash")
            .chars()
            .take(LONGEST_TITLE)
            .collect();
        let mut address = Url::parse(brand::REPOSITORY).ok()?;
        address.path_segments_mut().ok()?.extend(["issues", "new"]);
        address
            .query_pairs_mut()
            .append_pair("template", FORM)
            .append_pair("title", &title);
        let with_report = |report: &str| {
            let mut address = address.clone();
            address.query_pairs_mut().append_pair("report", report);
            address
        };
        let whole = with_report(&self.text);
        if whole.as_str().len() <= LONGEST_ADDRESS {
            return Some(whole);
        }
        let mut room = LONGEST_ADDRESS - with_report(CUT).as_str().len();
        let fits = |line: &&str| {
            let needed = url::form_urlencoded::byte_serialize(line.as_bytes()).map(str::len);
            let left = room.checked_sub(needed.sum());
            room = left.unwrap_or_default();
            left.is_some()
        };
        let part: String = self.text.split_inclusive('\n').take_while(fits).collect();
        Some(with_report(&format!("{part}{CUT}")))
    }
}

fn time_of(name: &str) -> Option<Timestamp> {
    let kinds = [Kind::Crash, Kind::Fault];
    let time = kinds
        .iter()
        .find_map(|kind| name.strip_prefix(kind.prefix()))?;
    let time = DateTime::strptime(TIME, time.strip_suffix(ENDING)?).ok()?;
    TimeZone::UTC.to_timestamp(time).ok()
}

#[cfg(test)]
mod tests {
    use std::{collections::HashMap, io::Write};

    use jiff::ToSpan;

    use super::*;

    fn write(reports: &Reports, kind: Kind, second: i64) {
        let at = Timestamp::from_second(1_800_000_000).unwrap() + second.seconds();
        write!(reports.begin(kind, at).unwrap(), "{second}").unwrap();
    }

    fn reports() -> (tempfile::TempDir, Reports) {
        let folder = tempfile::tempdir().unwrap();
        let reports = Reports::in_folder(folder.path().join("crashes"));
        (folder, reports)
    }

    #[test]
    fn a_crash_is_told_once_and_a_fault_never() {
        let (_folder, reports) = reports();
        assert_eq!(reports.newest(), None);
        write(&reports, Kind::Fault, 1);
        assert_eq!(reports.unread(), None);
        assert_eq!(reports.newest().unwrap().text, "1");
        write(&reports, Kind::Crash, 2);
        write(&reports, Kind::Fault, 3);
        assert_eq!(reports.unread().unwrap().text, "2");
        reports.mark_read();
        assert_eq!(reports.unread(), None);
        assert_eq!(reports.newest().unwrap().text, "3");
        write(&reports, Kind::Crash, 4);
        assert_eq!(reports.unread().unwrap().text, "4");
    }

    #[test]
    fn two_crashes_within_a_minute_are_in_a_row() {
        let (_folder, reports) = reports();
        write(&reports, Kind::Crash, 0);
        assert!(!reports.crashes_in_a_row());
        write(&reports, Kind::Crash, 100);
        write(&reports, Kind::Fault, 110);
        assert!(!reports.crashes_in_a_row());
        write(&reports, Kind::Crash, 160);
        assert!(reports.crashes_in_a_row());
        reports.mark_read();
        assert!(!reports.crashes_in_a_row());
    }

    #[test]
    fn only_the_newest_reports_are_kept() {
        let (_folder, reports) = reports();
        fs::create_dir_all(reports.folder()).unwrap();
        fs::write(reports.folder().join("mine.txt"), "").unwrap();
        (0..15).for_each(|second| write(&reports, Kind::Fault, second));
        assert_eq!(reports.newest_first().count(), MOST_REPORTS);
        assert_eq!(reports.newest().unwrap().text, "14");
        assert!(reports.folder().join("mine.txt").exists());
    }

    #[test]
    fn an_issue_holds_as_much_as_fits() {
        let report = |rest: &str| Report {
            name: String::new(),
            text: format!("Serenade 1.0.0\n{ERROR}out of bounds & more\n{rest}"),
        };
        let parts = |report: &Report| {
            let address = report.issue().unwrap();
            assert!(address.as_str().len() <= LONGEST_ADDRESS);
            assert!(address.path().ends_with("/serenade/issues/new"));
            let known: HashMap<_, _> = address.query_pairs().into_owned().collect();
            assert_eq!(known["template"], FORM);
            (known["title"].clone(), known["report"].clone())
        };
        let short = report("the end");
        let (title, told) = parts(&short);
        assert_eq!(title, "out of bounds & more");
        assert_eq!(told, short.text);
        let (_, told) = parts(&report(&"é&\n".repeat(5_000)));
        assert!(told.contains("é&\n") && told.ends_with(CUT), "{told}");
    }
}
