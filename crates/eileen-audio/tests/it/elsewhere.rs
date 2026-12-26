//! What other programs do with sound, as the core hears of it: a script stands in for the
//! operating system's answers, and paused time for the seconds between them.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};

use eileen_audio::elsewhere::{Look, Uses, component};
use eileen_contracts::core_io::{ActivityEvent, Input};
use tokio::time::{advance, sleep};

use crate::support::{Running, logged, messages, ms};

const QUIET: Uses = Uses { microphone: false, playing: false };
const CALL: Uses = Uses { microphone: true, playing: true };
const FILM: Uses = Uses { microphone: false, playing: true };

/// What every look sees until the test says something else.
#[derive(Clone)]
struct Mac(Arc<Mutex<Option<Uses>>>);

impl Mac {
    fn new(uses: Option<Uses>) -> Self {
        Self(Arc::new(Mutex::new(uses)))
    }

    fn does(&self, uses: Option<Uses>) {
        *self.0.lock().unwrap() = uses;
    }

    fn look(&self) -> Look {
        let now = Arc::clone(&self.0);
        Arc::new(move || *now.lock().unwrap())
    }
}

const fn call(on: bool) -> Input {
    Input::Activity(ActivityEvent::MicInUseElsewhere(on))
}

const fn plays(playing: bool) -> Input {
    Input::Activity(ActivityEvent::OtherAudio { playing })
}

/// How many looks in a row a film takes to count, and a use to be over.
const SETTLES: u64 = 6;
/// How many misses in a row make it unknown.
const UNKNOWN: u64 = 20;

/// Waits for `looks` more looks.
async fn looks(looks: u64) {
    sleep(ms(250 * looks)).await;
}

/// The component over `mac`, after its first look.
async fn started(mac: &Mac) -> Running {
    let running = Running::of(component(mac.look()), 8);
    sleep(ms(100)).await;
    running
}

#[tokio::test(start_paused = true)]
async fn the_first_look_is_told_also_when_nobody_uses_anything() {
    let mut running = started(&Mac::new(Some(QUIET))).await;
    assert_eq!(running.inputs(), [call(false), plays(false)]);
    looks(40).await;
    assert_eq!(running.inputs(), [], "and then only what changes");
    running.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_call_counts_at_once_and_ends_after_a_while_without_it() {
    let mac = Mac::new(Some(QUIET));
    let mut running = started(&mac).await;
    running.inputs();
    mac.does(Some(CALL));
    looks(1).await;
    assert_eq!(running.inputs(), [call(true)]);
    looks(SETTLES - 1).await;
    assert_eq!(running.inputs(), [plays(true)]);
    // The call moves to a headset, and for a second nobody has a microphone.
    mac.does(Some(QUIET));
    looks(SETTLES - 1).await;
    mac.does(Some(CALL));
    looks(10).await;
    assert_eq!(running.inputs(), []);
    mac.does(Some(QUIET));
    looks(SETTLES - 1).await;
    assert_eq!(running.inputs(), []);
    looks(1).await;
    assert_eq!(running.inputs(), [call(false), plays(false)]);
    running.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_short_alert_does_not_count_as_playing_and_a_film_does() {
    let mac = Mac::new(Some(QUIET));
    let mut running = started(&mac).await;
    running.inputs();
    for _ in 0..3 {
        mac.does(Some(FILM));
        looks(SETTLES - 1).await;
        mac.does(Some(QUIET));
        looks(1).await;
    }
    assert_eq!(running.inputs(), [], "three alerts");
    mac.does(Some(FILM));
    looks(SETTLES).await;
    assert_eq!(running.inputs(), [plays(true)]);
    running.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_film_that_already_plays_counts_from_the_start() {
    let mut running = started(&Mac::new(Some(FILM))).await;
    assert_eq!(running.inputs(), [call(false), plays(true)]);
    running.stop().await;
}

#[tokio::test(start_paused = true)]
async fn what_cannot_be_read_counts_as_playing_until_it_can() {
    let mac = Mac::new(Some(QUIET));
    let mut running = started(&mac).await;
    running.inputs();
    mac.does(None);
    looks(UNKNOWN - 1).await;
    assert_eq!(running.inputs(), [], "a bad moment");
    looks(UNKNOWN).await;
    assert_eq!(running.inputs(), [plays(true)]);
    mac.does(Some(QUIET));
    looks(SETTLES).await;
    assert_eq!(running.inputs(), [plays(false)]);
    running.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_mac_that_never_tells_is_never_said_to_be_free_of_calls() {
    let mut running = started(&Mac::new(None)).await;
    looks(2 * UNKNOWN).await;
    assert_eq!(running.inputs(), [plays(true)]);
    running.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_call_stays_one_while_nothing_can_be_read() {
    let mac = Mac::new(Some(Uses { microphone: true, playing: false }));
    let mut running = started(&mac).await;
    assert_eq!(running.inputs(), [call(true), plays(false)]);
    mac.does(None);
    looks(2 * UNKNOWN).await;
    assert_eq!(running.inputs(), [plays(true)]);
    running.stop().await;
}

/// How many looks were out at once, at most.
#[derive(Default)]
struct Out {
    now: AtomicU32,
    most: AtomicU32,
}

/// Looks that answer only once the test has let go of the sender.
fn hang(out: &Arc<Out>) -> (Look, SyncSender<()>) {
    let (go, goes) = sync_channel(0);
    let (goes, out) = (Mutex::new(goes), Arc::clone(out));
    let look = move || {
        let now = out.now.fetch_add(1, Ordering::SeqCst) + 1;
        out.most.fetch_max(now, Ordering::SeqCst);
        let _gone = goes.lock().unwrap_or_else(PoisonError::into_inner).recv();
        out.now.fetch_sub(1, Ordering::SeqCst);
        Some(QUIET)
    };
    (Arc::new(look), go)
}

/// Moves paused time by `looks`, which it does not do by itself while a look hangs.
async fn hung(looks: u64) {
    for _ in 0..looks * 5 {
        advance(ms(50)).await;
        tokio::task::yield_now().await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_look_that_hangs_is_waited_for_and_no_second_one_starts() {
    let out = Arc::default();
    let (look, go) = hang(&out);
    let mut running = Running::of(component(look), 8);
    hung(2 * UNKNOWN).await;
    assert_eq!(running.inputs(), [plays(true)], "ten seconds without an answer");
    drop(go);
    looks(1).await;
    assert_eq!(running.inputs(), [call(false)]);
    looks(SETTLES).await;
    assert_eq!(running.inputs(), [plays(false)]);
    running.stop().await;
    assert_eq!(out.most.load(Ordering::SeqCst), 1, "looks out at once");
}

#[tokio::test(start_paused = true)]
async fn a_late_answer_counts_and_the_next_look_does_not_wait_for_long() {
    let out = Arc::default();
    let (look, go) = hang(&out);
    let mac = Mac::new(Some(QUIET));
    let (first, then) = (look, mac.look());
    // The first look sees nobody, late; those after it see a call at once.
    let late = AtomicU32::new(0);
    let look = move || if late.fetch_add(1, Ordering::SeqCst) == 0 { first() } else { then() };
    let mut running = Running::of(component(Arc::new(look)), 8);
    hung(3).await;
    assert_eq!(running.inputs(), []);
    mac.does(Some(CALL));
    drop(go);
    looks(2).await;
    assert_eq!(running.inputs(), [call(false), plays(false), call(true)]);
    running.stop().await;
}

#[tokio::test(start_paused = true)]
async fn what_a_full_queue_refuses_is_told_after_a_later_look() {
    let mac = Mac::new(Some(QUIET));
    let mut running = Running::of(component(mac.look()), 1);
    sleep(ms(100)).await;
    assert_eq!(running.inputs(), [call(false)], "room for one");
    looks(1).await;
    assert_eq!(running.inputs(), [plays(false)]);
    running.stop().await;
}

#[test]
fn a_person_is_told_when_a_call_keeps_her_quiet_and_when_none_can_be_told() {
    const TAKEN: &str = "Another program uses the microphone, so Eileen takes it for a call: she \
                         says nothing aloud, and listens only to what begins with her name. \
                         `eileen doctor audio` says which program it is.";
    const FREE: &str = "No other program uses the microphone any more: Eileen speaks again.";
    const UNTOLD: &str = "Eileen cannot tell whether another program is in a call, so mute her \
                          while you are in one.";
    const UNENDED: &str = "Eileen cannot tell any more whether the call in another program goes \
                           on, so she stays quiet. If it is over, start her again.";
    const TOLD: &str = "Eileen can tell again whether another program is in a call.";
    let ((), log) = logged(async {
        let mac = Mac::new(Some(QUIET));
        let running = started(&mac).await;
        for uses in [None, Some(CALL), None, Some(CALL), Some(QUIET)] {
            mac.does(uses);
            looks(2 * UNKNOWN).await;
        }
        running.stop().await;
    });
    let said = [UNTOLD, TOLD, TAKEN, UNENDED, FREE].map(|text| messages(&log, text).len());
    assert_eq!(said, [1, 2, 1, 1, 1]);
}
