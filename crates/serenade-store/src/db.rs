use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use rusqlite::{Connection, MAIN_DB, OpenFlags, backup::Progress};
use serenade_core::Version;

use crate::{StoreError, whole_file};

const UPGRADES: [&str; 8] = [
    include_str!("migrations/1.sql"),
    include_str!("migrations/2.sql"),
    include_str!("migrations/3.sql"),
    include_str!("migrations/4.sql"),
    include_str!("migrations/5.sql"),
    include_str!("migrations/6.sql"),
    include_str!("migrations/7.sql"),
    include_str!("migrations/8.sql"),
];
const UPGRADE_COPIES: usize = 2;
const DAILY_COPIES: usize = 3;
const PATIENCE: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Recovery {
    FromCopyOf(String),
    StartedEmpty,
}

pub fn open(path: &Path) -> Result<(Connection, Option<Recovery>), StoreError> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let (mut database, recovery) = match open_healthy(path) {
        Err(StoreError::Damaged) => {
            let recovery = recover(path)?;
            (open_healthy(path)?, Some(recovery))
        }
        healthy => (healthy?, None),
    };
    upgrade(&mut database, path, &UPGRADES)?;
    if matches!(recovery, Some(Recovery::FromCopyOf(_))) {
        database.execute_batch("DELETE FROM outbox; DELETE FROM reports;")?;
    }
    if let Err(error) = copy_once_a_day(&database, path) {
        tracing::warn!(%error, "the daily copy of the database failed");
    }
    Ok((database, recovery))
}

/// A database with the same tables that never touches the disk. Its rows may belong to
/// accounts that only the one on the disk knows.
pub fn in_memory() -> Result<Connection, StoreError> {
    let database = Connection::open_in_memory()?;
    database.pragma_update(None, "foreign_keys", false)?;
    database.pragma_update(None, "temp_store", "MEMORY")?;
    for upgrade in UPGRADES {
        database.execute_batch(upgrade)?;
    }
    Ok(database)
}

fn open_healthy(path: &Path) -> Result<Connection, StoreError> {
    let database = Connection::open(path)?;
    database.busy_timeout(PATIENCE)?;
    database.pragma_update(None, "journal_mode", "WAL")?;
    database.pragma_update(None, "synchronous", "FULL")?;
    database.pragma_update(None, "foreign_keys", true)?;
    check(&database)?;
    Ok(database)
}

fn check(database: &Connection) -> Result<(), StoreError> {
    let verdict: String = database.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
    if verdict == "ok" {
        Ok(())
    } else {
        Err(StoreError::Damaged)
    }
}

fn recover(path: &Path) -> Result<Recovery, StoreError> {
    let moment = clock("%Y-%m-%d-%H%M%S")?;
    for part in ["", "-wal", "-shm"] {
        let part = whole_file::with_ending(path, part);
        if part.exists() {
            whole_file::set_aside(&part, &format!(".broken-{moment}"))?;
        }
    }
    for (day, copy) in copies(path, ".day-")?.into_iter().rev() {
        let healthy = Connection::open_with_flags(&copy, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(StoreError::from)
            .and_then(|database| check(&database));
        if healthy.is_ok() {
            fs::copy(copy, path)?;
            tracing::warn!(day, "the database was damaged, a copy is used");
            return Ok(Recovery::FromCopyOf(day));
        }
    }
    tracing::warn!("the database was damaged and has no good copy");
    Ok(Recovery::StartedEmpty)
}

fn upgrade(database: &mut Connection, path: &Path, upgrades: &[&str]) -> Result<(), StoreError> {
    let version: usize = database.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version > upgrades.len() {
        let needed = database.query_row("SELECT needs_app FROM about", [], |row| row.get(0));
        return Err(StoreError::TooNew(needed.unwrap_or_default()));
    }
    if version > 0 && version < upgrades.len() {
        let copy = whole_file::with_ending(path, &format!(".bak-{version:04}"));
        copy_to(database, &copy)?;
        remove_oldest(copies(path, ".bak-")?, UPGRADE_COPIES)?;
    }
    for (number, upgrade) in (1..).zip(upgrades).skip(version) {
        let change = database.transaction()?;
        change.execute_batch(upgrade)?;
        change.execute("DELETE FROM about", [])?;
        change.execute(
            "INSERT INTO about (needs_app) VALUES (?)",
            [Version::own().to_string()],
        )?;
        change.pragma_update(None, "user_version", number)?;
        change.commit()?;
    }
    Ok(())
}

fn copy_once_a_day(database: &Connection, path: &Path) -> Result<(), StoreError> {
    let copy = whole_file::with_ending(path, &format!(".day-{}", clock("%Y-%m-%d")?));
    if copy.exists() {
        return Ok(());
    }
    let unfinished = whole_file::with_ending(path, ".copy");
    copy_to(database, &unfinished)?;
    fs::rename(unfinished, copy)?;
    Ok(remove_oldest(copies(path, ".day-")?, DAILY_COPIES)?)
}

fn copy_to(database: &Connection, copy: &Path) -> rusqlite::Result<()> {
    database.backup(MAIN_DB, copy, None::<fn(Progress)>)
}

fn copies(path: &Path, ending: &str) -> std::io::Result<Vec<(String, PathBuf)>> {
    let start = whole_file::with_ending(path, ending);
    let start = start.file_name().unwrap_or_default().to_string_lossy();
    let mut copies = Vec::new();
    for file in fs::read_dir(path.parent().unwrap_or(Path::new(".")))? {
        let file = file?.path();
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        if let Some(name) = name.strip_prefix(start.as_ref()) {
            copies.push((name.to_owned(), file));
        }
    }
    copies.sort();
    Ok(copies)
}

fn remove_oldest(copies: Vec<(String, PathBuf)>, kept: usize) -> std::io::Result<()> {
    let surplus = copies.len().saturating_sub(kept);
    copies
        .iter()
        .take(surplus)
        .try_for_each(|(_, copy)| fs::remove_file(copy))
}

fn clock(format: &str) -> Result<String, StoreError> {
    let text = "SELECT strftime(?, 'now', 'localtime')";
    Ok(Connection::open_in_memory()?.query_row(text, [format], |row| row.get(0))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(folder: &Path) -> Vec<String> {
        let files = fs::read_dir(folder).unwrap();
        let mut names: Vec<_> = files
            .map(|file| file.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn set_volume(database: &Connection, volume: u8) {
        let change = "UPDATE player_state SET volume = ?";
        database.execute(change, [volume]).unwrap();
    }

    fn volume(database: &Connection) -> u8 {
        let question = "SELECT volume FROM player_state";
        database.query_row(question, [], |row| row.get(0)).unwrap()
    }

    fn add_waiting_change(database: &Connection) {
        let change = "INSERT OR IGNORE INTO logins VALUES (1, 0, 0);
            INSERT OR IGNORE INTO accounts (id, login_id, channel_key, name, auth_user, tier)
                VALUES (1, 1, 'a', 'A', 0, '\"free\"');
            INSERT OR IGNORE INTO outbox (account_id, kind, target, wish) VALUES (1, 'a', 'b', '');
            INSERT OR IGNORE INTO reports (id, service, report, made_at) VALUES (1, 'a', '', 0);";
        database.execute_batch(change).unwrap();
        assert_eq!(waiting_changes(database), 2);
    }

    fn waiting_changes(database: &Connection) -> u64 {
        let question = "SELECT (SELECT count(*) FROM outbox) + (SELECT count(*) FROM reports)";
        database.query_row(question, [], |row| row.get(0)).unwrap()
    }

    #[test]
    fn a_damaged_database_comes_back_from_the_newest_good_copy() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("serenade.db");
        let copy = |day: &str| folder.path().join(format!("serenade.db.day-{day}"));
        for (day, volume) in [("2026-12-01", 1), ("2026-12-02", 2)] {
            let (database, recovery) = open(&path).unwrap();
            assert_eq!(recovery, None);
            set_volume(&database, volume);
            add_waiting_change(&database);
            copy_to(&database, &copy(day)).unwrap();
        }
        fs::write(copy("2026-12-03"), "not a database at all, just text").unwrap();
        for today in names(folder.path()) {
            let is_from_today = today.contains(".day-") && !today.contains("2026-12-0");
            if is_from_today {
                fs::remove_file(folder.path().join(today)).unwrap();
            }
        }
        fs::write(&path, vec![b'x'; 9000]).unwrap();
        let (database, recovery) = open(&path).unwrap();
        assert_eq!(recovery, Some(Recovery::FromCopyOf("2026-12-02".into())));
        assert_eq!(volume(&database), 2);
        assert_eq!(waiting_changes(&database), 0);
        let broken = names(folder.path());
        assert!(
            broken
                .iter()
                .any(|name| name.starts_with("serenade.db.broken-"))
        );
    }

    #[test]
    fn without_a_good_copy_it_starts_empty() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("serenade.db");
        fs::write(
            &path,
            "nonsense that is longer than a header of a database".repeat(9),
        )
        .unwrap();
        let (database, recovery) = open(&path).unwrap();
        assert_eq!(recovery, Some(Recovery::StartedEmpty));
        assert_eq!(volume(&database), 100);
    }

    #[test]
    fn newer_data_is_left_alone() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("serenade.db");
        let (database, _) = open(&path).unwrap();
        database
            .execute("UPDATE about SET needs_app = '9.1.0'", [])
            .unwrap();
        database.pragma_update(None, "user_version", 99).unwrap();
        drop(database);
        let before = fs::read(&path).unwrap();
        let refused = open(&path).unwrap_err();
        assert!(matches!(&refused, StoreError::TooNew(needed) if needed == "9.1.0"));
        assert_eq!(fs::read(&path).unwrap(), before);
    }

    #[test]
    fn every_upgrade_leaves_a_copy_and_two_stay() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("serenade.db");
        let (mut database, _) = open(&path).unwrap();
        let mut upgrades = UPGRADES.to_vec();
        for name in ["one", "two", "three"] {
            upgrades.push(Box::leak(
                format!("CREATE TABLE {name} (x INTEGER)").into_boxed_str(),
            ));
            upgrade(&mut database, &path, &upgrades).unwrap();
        }
        let kept: Vec<_> = copies(&path, ".bak-").unwrap();
        let kept: Vec<_> = kept.into_iter().map(|(name, _)| name).collect();
        let newest = [1, 2].map(|later| format!("{:04}", UPGRADES.len() + later));
        assert_eq!(kept, newest);
        let broken = [&upgrades[..], &["CREATE TABLE four (x INTEGER); nonsense"]].concat();
        assert!(upgrade(&mut database, &path, &broken).is_err());
        assert!(database.execute("SELECT * FROM four", []).is_err());
    }

    #[test]
    fn saved_videos_come_to_a_database_of_an_older_version() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("serenade.db");
        let mut older = Connection::open(&path).unwrap();
        upgrade(&mut older, &path, &UPGRADES[..7]).unwrap();
        older
            .execute("UPDATE player_state SET volume = 7", [])
            .unwrap();
        drop(older);
        let (database, recovery) = open(&path).unwrap();
        assert_eq!(recovery, None);
        assert_eq!(volume(&database), 7);
        let videos = "SELECT count(*) FROM youtube_songs";
        let videos: u32 = database.query_row(videos, [], |row| row.get(0)).unwrap();
        assert_eq!(videos, 0);
    }

    #[test]
    fn three_daily_copies_stay() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("serenade.db");
        for day in 1..=5 {
            let old = folder
                .path()
                .join(format!("serenade.db.day-2020-01-0{day}"));
            fs::write(old, "").unwrap();
        }
        drop(open(&path).unwrap());
        drop(open(&path).unwrap());
        let kept = copies(&path, ".day-").unwrap();
        assert_eq!(kept.len(), DAILY_COPIES);
        assert_eq!(kept[1].0, "2020-01-05");
        assert_eq!(kept[2].0, clock("%Y-%m-%d").unwrap());
    }
}
