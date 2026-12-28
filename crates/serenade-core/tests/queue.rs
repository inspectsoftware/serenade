use proptest::prelude::*;
use serenade_core::{
    VideoId,
    account::Marks,
    catalogue::{Song, SongKind},
    provider::Reason,
    queue::{AddedBy, Batch, Entry, EntryId, Queue, Repeat, SavedQueue, Step},
};

fn song(number: usize) -> Song {
    Song {
        id: VideoId::parse(&format!("{number:011}")).unwrap(),
        title: format!("Song {number}"),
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
    }
}

fn batch(numbers: impl IntoIterator<Item = usize>) -> Batch {
    Batch {
        songs: numbers.into_iter().map(song).collect(),
        origin: None,
        added_by: AddedBy::Listener,
    }
}

fn radio(numbers: impl IntoIterator<Item = usize>) -> Batch {
    Batch {
        added_by: AddedBy::Radio,
        ..batch(numbers)
    }
}

fn filled(count: usize) -> Queue {
    let mut queue = Queue::default();
    queue.replace(batch(0..count), 0, 1);
    queue
}

fn numbers(queue: &Queue) -> Vec<usize> {
    let number = |entry: &Entry| entry.song.id.as_str().parse().unwrap();
    queue.entries().map(number).collect()
}

fn ids(queue: &Queue) -> Vec<EntryId> {
    queue.entries().map(|entry| entry.id).collect()
}

fn playing(queue: &Queue) -> usize {
    queue.current().unwrap().song.id.as_str().parse().unwrap()
}

fn skip(queue: &mut Queue) -> bool {
    let next = queue.next(Step::Asked, |_| false);
    next.inspect(|id| queue.go_to(*id)).is_some()
}

#[test]
fn songs_go_where_the_listener_puts_them() {
    let mut queue = filled(3);
    queue.add_next(batch([10, 11]));
    queue.add_last(radio([20, 21]));
    queue.add_last(batch([12]));
    assert_eq!(numbers(&queue), [0, 10, 11, 1, 2, 12, 20, 21]);
    let last = ids(&queue)[7];
    queue.move_to(last, 1);
    assert_eq!(numbers(&queue), [0, 21, 10, 11, 1, 2, 12, 20]);
}

#[test]
fn a_song_added_while_similar_songs_play_comes_after_the_current_one() {
    let mut queue = filled(1);
    queue.add_last(radio([20, 21, 22]));
    skip(&mut queue);
    skip(&mut queue);
    queue.add_last(batch([5]));
    assert_eq!(numbers(&queue), [0, 20, 21, 5, 22]);
}

#[test]
fn the_first_song_added_to_an_empty_queue_is_the_current_one() {
    let mut queue = Queue::default();
    assert_eq!(queue.next(Step::Asked, |_| false), None);
    queue.add_last(batch([4, 5]));
    assert_eq!(playing(&queue), 4);
}

#[test]
fn removing_one_of_two_equal_songs_leaves_the_other() {
    let mut queue = Queue::default();
    queue.replace(batch([7, 7, 7]), 0, 1);
    let second = ids(&queue)[1];
    queue.remove(&[second]);
    assert_eq!(numbers(&queue), [7, 7]);
    assert!(!ids(&queue).contains(&second));
}

#[test]
fn removing_the_current_song_moves_on_to_the_one_after_it() {
    let mut queue = filled(4);
    skip(&mut queue);
    let gone: Vec<_> = ids(&queue)[1..3].to_vec();
    queue.remove(&gone);
    assert_eq!(playing(&queue), 3);
    let last = ids(&queue)[1];
    queue.remove(&[last]);
    assert_eq!(playing(&queue), 0);
    let all = ids(&queue);
    queue.remove(&all);
    assert!(queue.current().is_none() && queue.is_empty());
}

#[test]
fn shuffle_off_brings_the_order_back_and_keeps_added_songs() {
    let mut queue = filled(30);
    queue.go_to(ids(&queue)[4]);
    queue.shuffle(99);
    let shuffled = numbers(&queue);
    assert_eq!(shuffled[0], 4);
    assert_ne!(shuffled[1..], *(1..30).collect::<Vec<_>>());
    queue.add_next(batch([50]));
    queue.add_last(batch([60]));
    assert_eq!(numbers(&queue)[1], 50);
    queue.unshuffle();
    let mut expected: Vec<_> = (0..30).collect();
    expected.insert(5, 50);
    expected.push(60);
    assert_eq!(numbers(&queue), expected);
    assert_eq!(playing(&queue), 4);
}

#[test]
fn previous_follows_what_was_heard() {
    let mut queue = filled(20);
    queue.shuffle(3);
    let mut heard = vec![playing(&queue)];
    for _ in 0..5 {
        skip(&mut queue);
        heard.push(playing(&queue));
    }
    queue.unshuffle();
    let unheard = numbers(&queue).iter().position(|it| !heard.contains(it));
    queue.go_to(ids(&queue)[unheard.unwrap()]);
    while let Some(expected) = heard.pop() {
        queue.go_back().unwrap();
        assert_eq!(playing(&queue), expected);
    }
}

#[test]
fn previous_without_a_past_is_the_song_above() {
    let mut queue = Queue::default();
    queue.replace(batch(0..3), 2, 1);
    queue.go_back();
    queue.go_back();
    assert_eq!(playing(&queue), 0);
    assert_eq!(queue.go_back(), None);
}

#[test]
fn repeat_decides_what_comes_after_the_last_song() {
    let mut queue = Queue::default();
    queue.replace(batch(0..2), 1, 1);
    let (first, last) = (ids(&queue)[0], ids(&queue)[1]);
    assert_eq!(queue.next(Step::SongEnded, |_| false), None);
    queue.set_repeat(Repeat::All);
    assert_eq!(queue.next(Step::SongEnded, |_| false), Some(first));
    queue.set_repeat(Repeat::One);
    assert_eq!(queue.next(Step::SongEnded, |_| false), Some(last));
    assert_eq!(queue.next(Step::Asked, |_| false), None);
}

#[test]
fn clearing_can_be_undone() {
    let mut queue = filled(5);
    skip(&mut queue);
    let cleared = queue.clear();
    assert_eq!(numbers(&queue), [1]);
    queue.add_last(batch([9]));
    skip(&mut queue);
    queue.undo_clear(cleared);
    assert_eq!(numbers(&queue), [0, 1, 2, 3, 4, 9]);
    assert_eq!(playing(&queue), 9);
}

#[test]
fn an_impossible_saved_order_is_ignored() {
    let saved = SavedQueue {
        shuffled: Some(vec![EntryId(1), EntryId(1), EntryId(77)]),
        current: Some(EntryId(99)),
        ..filled(3).saved()
    };
    let queue = Queue::from_saved(saved);
    assert_eq!(numbers(&queue), [0, 1, 2]);
    assert!(!queue.is_shuffled());
    assert_eq!(playing(&queue), 0);
}

#[derive(Clone, Debug)]
enum Act {
    Next(usize),
    Last(usize),
    Similar(usize),
    Move(usize, usize),
    Remove(usize),
    Clear,
    ClearAndUndo,
    Shuffle(u64),
    Unshuffle,
    Skip,
    Back,
    Click(usize),
    Block(usize),
    Repeat(Repeat),
}

fn any_act() -> impl Strategy<Value = Act> {
    prop_oneof![
        (0..4_usize).prop_map(Act::Next),
        (0..4_usize).prop_map(Act::Last),
        (0..4_usize).prop_map(Act::Similar),
        any::<(usize, usize)>().prop_map(|(id, to)| Act::Move(id, to % 40)),
        any::<usize>().prop_map(Act::Remove),
        Just(Act::Clear),
        Just(Act::ClearAndUndo),
        any::<u64>().prop_map(Act::Shuffle),
        Just(Act::Unshuffle),
        Just(Act::Skip),
        Just(Act::Back),
        any::<usize>().prop_map(Act::Click),
        (0..12_usize).prop_map(Act::Block),
        prop_oneof![Just(Repeat::Off), Just(Repeat::All), Just(Repeat::One)].prop_map(Act::Repeat),
    ]
}

fn perform(queue: &mut Queue, act: Act) {
    let pick = |queue: &Queue, at: usize| (!queue.is_empty()).then(|| ids(queue)[at % queue.len()]);
    match act {
        Act::Next(count) => queue.add_next(batch(0..count)),
        Act::Last(count) => queue.add_last(batch(4..4 + count)),
        Act::Similar(count) => queue.add_last(radio(8..8 + count)),
        Act::Move(at, to) => {
            if let Some(id) = pick(queue, at) {
                queue.move_to(id, to);
            }
        }
        Act::Remove(at) => queue.remove(pick(queue, at).as_slice()),
        Act::Clear => drop(queue.clear()),
        Act::ClearAndUndo => {
            let cleared = queue.clear();
            queue.undo_clear(cleared);
        }
        Act::Shuffle(seed) => queue.shuffle(seed),
        Act::Unshuffle => queue.unshuffle(),
        Act::Skip => drop(skip(queue)),
        Act::Back => drop(queue.go_back()),
        Act::Click(at) => {
            if let Some(id) = pick(queue, at) {
                queue.go_to(id);
            }
        }
        Act::Block(number) => queue.block(&song(number).id, Some(Reason::Gone)),
        Act::Repeat(repeat) => queue.set_repeat(repeat),
    }
}

proptest! {
    #[test]
    fn a_queue_stays_whole(acts in prop::collection::vec(any_act(), 0..60)) {
        let mut queue = filled(6);
        for act in acts {
            let before = queue.clone();
            let is_change_of_order = matches!(act, Act::Move(..) | Act::Shuffle(_) | Act::Unshuffle | Act::ClearAndUndo);
            perform(&mut queue, act);
            let mut unique = ids(&queue);
            unique.sort_unstable();
            unique.dedup();
            prop_assert_eq!(unique.len(), queue.len());
            prop_assert_eq!(queue.entries().count(), queue.len());
            prop_assert_eq!(queue.current().is_none(), queue.is_empty());
            if is_change_of_order {
                prop_assert_eq!(queue.current(), before.current());
                prop_assert_eq!(queue.len(), before.len());
            }
            let restored = Queue::from_saved(queue.saved());
            prop_assert_eq!(ids(&restored), ids(&queue));
            prop_assert_eq!(restored.next(Step::SongEnded, |_| false), queue.next(Step::SongEnded, |_| false));
        }
    }

    #[test]
    fn shuffling_twice_and_back_changes_nothing(count in 0..60_usize, seeds in any::<(u64, u64)>()) {
        let mut queue = filled(count);
        let before = numbers(&queue);
        queue.shuffle(seeds.0);
        queue.shuffle(seeds.1);
        queue.unshuffle();
        prop_assert_eq!(numbers(&queue), before);
    }

    #[test]
    fn a_queue_of_blocked_songs_stops(count in 1..30_usize, repeat in 0..3_usize, seed in any::<u64>()) {
        let mut queue = filled(count);
        queue.set_repeat([Repeat::Off, Repeat::All, Repeat::One][repeat]);
        queue.shuffle(seed);
        let mut steps = 0;
        while let Some(id) = queue.next(Step::SongEnded, |_| false) {
            steps += 1;
            prop_assert!(steps <= count);
            queue.go_to(id);
            let blocked = queue.current().unwrap().song.id.clone();
            queue.block(&blocked, Some(Reason::Gone));
        }
        prop_assert_eq!(queue.songs_ahead(|_| false), 0);
    }
}
