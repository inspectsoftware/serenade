use std::{
    env,
    io::{BufRead, BufReader},
    path::Path,
    process::{Command, Stdio},
    sync::Arc,
    time::Duration,
};

use serenade_core::{
    VideoId,
    account::Marks,
    catalogue::{Song, SongKind},
    queue::{AddedBy, Entry, EntryId, SavedQueue},
};
use serenade_store::Store;

const FOLDER: &str = "SERENADE_TEST_FOLDER";
const ROUNDS: u64 = 40;

fn queue(round: u64) -> SavedQueue {
    let entry = |place| Entry {
        id: EntryId(round * 100 + place),
        song: Arc::new(Song {
            id: VideoId::parse(&format!("{place:011}")).unwrap(),
            title: format!("round {round}"),
            artists: Vec::new(),
            album: None,
            duration: None,
            cover: None,
            kind: SongKind::Song,
            explicit: false,
            playable: true,
            note: None,
            counterpart: None,
            marks: Marks::default(),
        }),
        origin: None,
        added_by: AddedBy::Listener,
        blocked: None,
    };
    let entries: Vec<_> = (0..=round % 50).map(entry).collect();
    SavedQueue {
        current: entries.last().map(|entry| entry.id),
        entries,
        ..SavedQueue::default()
    }
}

#[tokio::test]
async fn saves_until_it_is_killed() {
    let Some(folder) = env::var_os(FOLDER) else {
        return;
    };
    let (store, _) = Store::open(&Path::new(&folder).join("serenade.db")).unwrap();
    let first = store.load_player().await.unwrap().position.as_millis() as u64;
    for round in first + 1..first + 100_000 {
        let queue = queue(round);
        let current = queue.current;
        store.save_queue(queue);
        store.save_position(current, Duration::from_millis(round));
        store.load_player().await.unwrap();
        println!("saved {round}");
    }
}

#[tokio::test]
async fn a_killed_process_loses_nothing_it_had_saved() {
    let folder = tempfile::tempdir().unwrap();
    for _ in 0..3 {
        let mut child = Command::new(env::current_exe().unwrap())
            .args(["--exact", "saves_until_it_is_killed", "--nocapture"])
            .env(FOLDER, folder.path())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let saved = lines.map_while(Result::ok).filter_map(|line| {
            let round = line.strip_prefix("saved ")?;
            round.parse::<u64>().ok()
        });
        let last = saved.take(ROUNDS as usize).last().unwrap();
        child.kill().unwrap();
        child.wait().unwrap();

        let (store, recovery) = Store::open(&folder.path().join("serenade.db")).unwrap();
        assert!(recovery.is_none());
        let record = store.load_player().await.unwrap();
        let position = record.position.as_millis() as u64;
        assert!(position >= last, "{position} is older than {last}");
        let round = record.queue.entries[0].id.0 / 100;
        assert!(round == position || round == position + 1);
        assert_eq!(record.queue, queue(round));
    }
}
