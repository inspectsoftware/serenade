use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::filter::LevelFilter;

const HIDDEN: &str = "***";
const LARGEST_FILE: u64 = 2 << 20;
const FILES: usize = 5;
const LONGEST_PLAIN_WORD: usize = 40;
const SECRET_LINES: [&str; 6] = [
    "cookie",
    "set-cookie",
    "authorization",
    "bearer",
    "sapisidhash",
    "x-goog-visitor-id",
];

#[must_use = "the log ends when this is dropped"]
pub struct Log(#[expect(dead_code, reason = "its drop writes the last lines")] WorkerGuard);

pub fn start(folder: &Path) -> io::Result<Log> {
    let (writer, guard) = tracing_appender::non_blocking(LogFiles::open(folder, LARGEST_FILE)?);
    tracing_subscriber::fmt()
        .with_max_level(LevelFilter::INFO)
        .with_ansi(false)
        .with_writer(writer)
        .try_init()
        .map_err(io::Error::other)?;
    Ok(Log(guard))
}

struct LogFiles {
    folder: PathBuf,
    largest: u64,
    file: File,
    written: u64,
}

impl LogFiles {
    fn open(folder: &Path, largest: u64) -> io::Result<Self> {
        fs::create_dir_all(folder)?;
        let file = append_to(&path(folder, 0))?;
        Ok(Self {
            written: file.metadata()?.len(),
            folder: folder.to_owned(),
            largest,
            file,
        })
    }

    fn begin_new_file(&mut self) -> io::Result<()> {
        for age in (1..FILES).rev() {
            let newer = path(&self.folder, age - 1);
            if newer.exists() {
                fs::rename(newer, path(&self.folder, age))?;
            }
        }
        self.file = append_to(&path(&self.folder, 0))?;
        self.written = 0;
        Ok(())
    }
}

impl Write for LogFiles {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let safe = redact(&String::from_utf8_lossy(bytes));
        if self.written > 0 && self.written + safe.len() as u64 > self.largest {
            self.begin_new_file()?;
        }
        self.file.write_all(safe.as_bytes())?;
        self.written += safe.len() as u64;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

fn path(folder: &Path, age: usize) -> PathBuf {
    match age {
        0 => folder.join("serenade.log"),
        _ => folder.join(format!("serenade.{age}.log")),
    }
}

fn append_to(path: &Path) -> io::Result<File> {
    OpenOptions::new().create(true).append(true).open(path)
}

pub fn redact(text: &str) -> String {
    text.split_inclusive('\n').map(redact_line).collect()
}

fn redact_line(line: &str) -> String {
    let is_between = |c: char| c.is_whitespace() || "\"'`,;()[]{}<>".contains(c);
    let mut safe = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(start) = rest.find(|c| !is_between(c)) {
        let (between, words) = rest.split_at(start);
        let (word, after) = words.split_at(words.find(is_between).unwrap_or(words.len()));
        safe += between;
        rest = after;
        let label = word.trim_end_matches([':', '=']).to_ascii_lowercase();
        if SECRET_LINES.contains(&label.as_str()) {
            safe += word;
            safe += " ";
            safe += HIDDEN;
            rest = if line.ends_with('\n') { "\n" } else { "" };
            break;
        }
        safe += &redact_word(word);
    }
    safe + rest
}

fn redact_word(word: &str) -> String {
    if let Some((scheme, address)) = word.split_once("://") {
        let host = address.split(['/', '?', '#']).next().unwrap_or_default();
        let host = host.rsplit('@').next().unwrap_or_default();
        return format!("{scheme}://{host}/{HIDDEN}");
    }
    if let Some((name, value)) = word.split_once('=')
        && (is_secret_name(name) || looks_random(value))
    {
        return format!("{name}={HIDDEN}");
    }
    if looks_random(word) {
        return HIDDEN.to_owned();
    }
    word.to_owned()
}

fn is_secret_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let parts = ["sid", "token", "secret", "password", "login_info", "psidts"];
    name.starts_with("__secure-") || parts.iter().any(|part| name.ends_with(part))
}

fn looks_random(word: &str) -> bool {
    word.len() >= LONGEST_PLAIN_WORD
        && word.bytes().any(|b| b.is_ascii_digit())
        && word
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_+/=%.|".contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLANTED: &str = "planted-secret";

    #[test]
    fn planted_secrets_do_not_reach_the_log() {
        let random = "CgtQbGFudGVkU2VjcmV0MTIzNDU2Nzg5MCiQ0cC4BjIKCgJERRIEEgAgOg%3D%3D";
        for line in [
            format!("GET https://r1.googlevideo.com/videoplayback?ip={PLANTED}&n=1 failed"),
            format!("(url: \"https://user:{PLANTED}@example.com:81/{PLANTED}\")"),
            format!("Cookie: SAPISID={PLANTED}; other={PLANTED}"),
            format!("SAPISID={PLANTED};"),
            format!("__Secure-3PSIDTS={PLANTED}"),
            format!("authorization = \"SAPISIDHASH 1_{PLANTED}\""),
            format!("access_token={PLANTED} rest"),
            format!("visitor={random}"),
            format!("visitor {random}"),
        ] {
            let safe = redact(&line);
            assert!(!safe.contains(PLANTED), "{safe}");
            assert!(!safe.contains("U2VjcmV0"), "{safe}");
            assert!(safe.contains(HIDDEN), "{safe}");
        }
    }

    #[test]
    fn ordinary_lines_stay_as_they_are() {
        for line in [
            "2026-12-28T20:00:00.123456Z  WARN serenade_player::prepare: way failed way=visionos.file\n",
            "the database at C:\\Users\\x\\AppData\\Local\\Serenade\\serenade.db is damaged\n",
            "first\n  second line, (with) \"signs\"\n",
            "",
        ] {
            assert_eq!(redact(line), line);
        }
        let url = "asked https://music.youtube.com/x?y=1 twice\n";
        assert_eq!(redact(url), "asked https://music.youtube.com/*** twice\n");
    }

    #[test]
    fn the_oldest_lines_go_when_the_files_are_full() {
        let folder = tempfile::tempdir().unwrap();
        let mut log = LogFiles::open(folder.path(), 100).unwrap();
        for number in 0..60 {
            writeln!(log, "line number {number:02} with some text").unwrap();
        }
        drop(log);
        let mut log = LogFiles::open(folder.path(), 100).unwrap();
        writeln!(log, "after a restart").unwrap();
        let files = fs::read_dir(folder.path()).unwrap().count();
        assert_eq!(files, FILES);
        let newest = fs::read_to_string(path(folder.path(), 0)).unwrap();
        assert!(newest.ends_with("after a restart\n"));
        let all = (0..FILES).map(|age| fs::metadata(path(folder.path(), age)).unwrap().len());
        assert!(all.max() <= Some(100));
    }

    #[test]
    fn a_warning_is_written_and_hides_its_secret() {
        let folder = tempfile::tempdir().unwrap();
        let log = start(folder.path()).unwrap();
        tracing::warn!(way = "visionos.file", "asking https://a.example/{PLANTED}");
        drop(log);
        let text = fs::read_to_string(path(folder.path(), 0)).unwrap();
        assert!(
            text.contains("WARN") && text.contains("visionos.file"),
            "{text}"
        );
        assert!(!text.contains(PLANTED), "{text}");
    }
}
