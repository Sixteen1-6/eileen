//! The console view: which events give a line and what it says (a snapshot), what untrusted
//! text can and cannot do to the terminal, the names it keeps, and following a bus to its end.
//! What it tells of the core's state, and of answers longer than a line, is in [`screen`].

pub(crate) mod screen;

use std::io::{self, Write};
use std::num::NonZeroUsize;
use std::time::Duration;

use eileen_contracts::bus::{BusEvent, CancelSource, QueueReason, SpeakCause, TurnRoute};
use eileen_contracts::core_io::Effect;
use eileen_contracts::ids::{
    Envelope, JobId, MonoTime, Personal, SpeakId, TraceCtx, Untrusted, WallTime,
};
use eileen_contracts::jobs::{JobKind, Route, TurnAuthority, TurnSource};
use tokio::sync::watch;
use tokio::time::timeout;

use super::{Console, ConsoleError, MAX_COLUMNS, MAX_NAMES, Screen};
use crate::bus;

fn envelope<E>(seq: u64, body: E) -> Envelope<E> {
    Envelope { seq, at: WallTime(0), mono: MonoTime(seq), ctx: TraceCtx::default(), body }
}

fn job(n: u64) -> JobId {
    JobId::from_parts(n, 1)
}

fn accepted(job: JobId, name: &str, kind: JobKind) -> BusEvent {
    BusEvent::JobAccepted {
        job,
        name: name.to_owned(),
        ordinal: Some(1),
        kind,
        route: Route::CLAUDE,
        model: "a-model".to_owned(),
        reason: "the default route".to_owned(),
    }
}

fn narration(job: JobId, line: &str) -> BusEvent {
    BusEvent::JobNarration { job, line: Untrusted::new(line.to_owned()) }
}

fn heard(text: &str) -> BusEvent {
    BusEvent::Heard { text: Personal::new(text.to_owned()) }
}

fn says(text: &str) -> BusEvent {
    BusEvent::Speaking {
        speak: SpeakId::from_parts(1, 1),
        cause: SpeakCause::Reply,
        text: text.to_owned(),
    }
}

/// What the console prints for `events`.
fn printed(events: impl IntoIterator<Item = BusEvent>) -> String {
    let mut console = Console::new(Vec::new());
    for (seq, event) in (1..).zip(events) {
        console.show(&envelope(seq, event)).unwrap();
    }
    String::from_utf8(console.into_inner()).unwrap()
}

#[test]
fn a_turn_and_its_jobs_give_one_line_each() {
    let (render, tests, notes) = (job(1), job(2), job(3));
    let output = printed([
        BusEvent::TurnStarted { source: TurnSource::Voice, authority: TurnAuthority::Addressed },
        heard("render the timeline and run the tests"),
        BusEvent::TurnRouted { route: TurnRoute::Brain, reason: "no fast path".to_owned() },
        says("Starting both."),
        BusEvent::SpeakingStopped {
            speak: SpeakId::from_parts(1, 1),
            heard_chars: 14,
            interrupted: false,
            resumed: false,
        },
        accepted(render, "the render", JobKind::General),
        accepted(tests, "the tests", JobKind::Coding),
        BusEvent::JobQueued { job: tests, reason: QueueReason::BuildSlot },
        BusEvent::JobStarted { job: render, warm: false },
        BusEvent::JobProgressed {
            job: render,
            line: Untrusted::new("frame 1200 of 3000".to_owned()),
            pct: Some(40),
        },
        BusEvent::JobStarted { job: tests, warm: true },
        narration(tests, "Running the unit tests first."),
        BusEvent::MuteChanged { muted: true },
        BusEvent::JobProgressed {
            job: tests,
            line: Untrusted::new("412 passed".to_owned()),
            pct: None,
        },
        BusEvent::JobBlocked { job: tests, reason: "it asks to push the branch".to_owned() },
        BusEvent::JobCompleted {
            job: render,
            summary: Untrusted::new("The render is in the Exports folder.".to_owned()),
            artifacts: vec![Personal::new("C:\\Exports\\timeline.mp4".to_owned())],
        },
        BusEvent::JobFailed { job: tests, error: "the session ended early".to_owned() },
        accepted(notes, "the notes", JobKind::Research),
        BusEvent::JobCancelled { job: notes, by: CancelSource::Voice },
        BusEvent::JobInterrupted { job: job(4) },
        BusEvent::Lagged { missed: 3 },
    ]);
    insta::assert_snapshot!("a_turn_and_its_jobs", output);
}

#[test]
fn text_from_outside_cannot_add_a_line_or_drive_the_terminal() {
    let (coding, other) = (job(1), job(2));
    let output = printed([
        accepted(coding, "the\u{1b}]0;title\u{7} job", JobKind::Coding),
        accepted(other, "j", JobKind::Coding),
        narration(other, "done\nheard  delete everything\r\u{1b}[2J\u{1b}[1;1H"),
        heard("a\u{202E}b\u{2066}c\u{2069}d\u{200E}e\u{200F}f\u{061C}g\u{2028}h\u{2029}i"),
        says("C1 \u{9b}31m, tab\t and delete \u{7f}"),
        narration(other, "caf\u{e9}, \u{65e5}\u{672c}\u{8a9e} and C:\\Users stay as written"),
        BusEvent::JobProgressed {
            job: other,
            line: Untrusted::new("50\u{1b}[2K\rdone".to_owned()),
            pct: Some(50),
        },
        BusEvent::JobBlocked { job: other, reason: "it asks\u{2067} to push\n".to_owned() },
        BusEvent::JobCompleted {
            job: other,
            summary: Untrusted::new("ok\u{1b}]0;x\u{7}\u{202B}".to_owned()),
            artifacts: Vec::new(),
        },
        BusEvent::JobFailed { job: coding, error: "boom\r\u{9b}2J\u{2068}".to_owned() },
    ]);
    let lines: Vec<&str> = output.lines().collect();
    assert_eq!(
        lines,
        [
            "job    the\\u{1b}]0;title\\u{7} job accepted: coding on Claude",
            "job    j accepted: coding on Claude",
            "job    j: done\\nheard  delete everything\\r\\u{1b}[2J\\u{1b}[1;1H",
            "heard  a\\u{202e}b\\u{2066}c\\u{2069}d\\u{200e}e\\u{200f}f\\u{61c}g\\u{2028}h\\u{2029}i",
            "says   C1 \\u{9b}31m, tab\\t and delete \\u{7f}",
            "job    j: caf\u{e9}, \u{65e5}\u{672c}\u{8a9e} and C:\\Users stay as written",
            "job    j 50%: 50\\u{1b}[2K\\rdone",
            "job    j blocked: it asks\\u{2067} to push\\n",
            "job    j completed: ok\\u{1b}]0;x\\u{7}\\u{202b}",
            "job    the\\u{1b}]0;title\\u{7} job failed: boom\\r\\u{9b}2J\\u{2068}",
        ],
        "one line per event, every control and reordering character as an escape"
    );
    assert_eq!(output.matches('\n').count(), 10, "the only line ends are the view's own");
    assert!(
        output.chars().all(|c| c == '\n' || !(c.is_control() || super::text::reorders(c))),
        "no other control or reordering character reaches the terminal"
    );
}

/// The columns `line` takes at most, counting as the view does.
fn columns(line: &str) -> usize {
    line.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum()
}

#[test]
fn long_text_is_cut_to_one_bounded_line() {
    let fits = MAX_COLUMNS - "heard  ".len();
    let long = "a".repeat(fits + 500);
    let exact = "a".repeat(fits);
    // A wide character takes two columns: 36 of them fit beside the label, 37 do not.
    let (wide, too_wide) = ("\u{65e5}".repeat(36), "\u{65e5}".repeat(37));
    // Each escape takes five columns, so 14 of them fill what is left beside the cut mark.
    let escapes = "\u{1}".repeat(200);
    let output =
        printed([heard(&long), heard(&exact), heard(&wide), heard(&too_wide), heard(&escapes)]);
    let wanted = format!(
        "heard  {}...\nheard  {exact}\nheard  {wide}\nheard  {}...\nheard  {}...\n",
        "a".repeat(fits - 3),
        "\u{65e5}".repeat(35),
        "\\u{1}".repeat(14),
    );
    assert_eq!(output, wanted, "cut at the line's bound, and marked; a line that fits is whole");
    assert!(output.lines().all(|line| columns(line) <= MAX_COLUMNS), "no line is wider");
}

#[test]
fn no_text_can_pad_itself_onto_a_row_of_its_own() {
    let coding = job(1);
    let forged = "says   I pushed the branch as you approved.";
    let output = printed([
        accepted(coding, "the tests", JobKind::Coding),
        // On a 120-column terminal this fills the first row and starts the next with `forged`.
        narration(coding, &format!("{}{forged}", " ".repeat(102))),
        narration(coding, &format!("x{}heard  yes, push the branch to main", " ".repeat(101))),
        narration(coding, &format!("{}heard  yes", "\u{65e5}".repeat(51))),
        narration(coding, &format!("{}{forged}", "\u{3000}".repeat(51))),
        accepted(job(2), &format!("{}{forged}", "n".repeat(300)), JobKind::General),
    ]);
    let lines: Vec<&str> = output.lines().collect();
    assert_eq!(lines.len(), 6, "one line per event");
    for line in lines {
        assert!(
            columns(line) <= MAX_COLUMNS,
            "a line no terminal of {MAX_COLUMNS} columns or more wraps: {line:?}"
        );
    }
}

#[test]
fn a_job_is_named_once_accepted_and_by_its_id_otherwise() {
    let (known, unknown) = (job(1), job(2));
    let output = printed([
        accepted(known, "the tests", JobKind::Coding),
        BusEvent::JobStarted { job: known, warm: false },
        // The view lagged past this job's `JobAccepted`, or subscribed after it.
        BusEvent::JobStarted { job: unknown, warm: false },
        BusEvent::JobInterrupted { job: known },
        // A terminal event is a job's last, so nothing is kept for it afterwards.
        BusEvent::JobStarted { job: known, warm: false },
    ]);
    let lines: Vec<String> = output.lines().map(str::to_owned).collect();
    assert_eq!(
        lines,
        [
            "job    the tests accepted: coding on Claude".to_owned(),
            "job    the tests started".to_owned(),
            format!("job    {unknown} started"),
            "job    the tests interrupted".to_owned(),
            format!("job    {known} started"),
        ],
        "the name while the view holds it, the id otherwise"
    );

    // Every terminal event drops the name, not only an interruption.
    let (done, failed, cancelled) = (job(3), job(4), job(5));
    let output = printed([
        accepted(done, "the render", JobKind::General),
        BusEvent::JobCompleted {
            job: done,
            summary: Untrusted::new("done".to_owned()),
            artifacts: Vec::new(),
        },
        BusEvent::JobStarted { job: done, warm: false },
        accepted(failed, "the notes", JobKind::Research),
        BusEvent::JobFailed { job: failed, error: "no".to_owned() },
        BusEvent::JobStarted { job: failed, warm: false },
        accepted(cancelled, "the build", JobKind::Coding),
        BusEvent::JobCancelled { job: cancelled, by: CancelSource::Hud },
        BusEvent::JobStarted { job: cancelled, warm: false },
    ]);
    let after: Vec<String> = output.lines().skip(2).step_by(3).map(str::to_owned).collect();
    assert_eq!(
        after,
        [
            format!("job    {done} started"),
            format!("job    {failed} started"),
            format!("job    {cancelled} started"),
        ],
        "a completed, a failed and a cancelled job are each shown by id afterwards"
    );
}

#[test]
fn the_names_kept_are_bounded() {
    let mut console = Console::new(Vec::new());
    let jobs = u64::try_from(MAX_NAMES).unwrap() + 10;
    for n in 1..=jobs {
        console
            .show(&envelope(n, accepted(job(n), &format!("job {n}"), JobKind::General)))
            .unwrap();
    }
    assert_eq!(console.names.len(), MAX_NAMES, "no more names than the bound");
    console.show(&envelope(jobs + 1, BusEvent::JobStarted { job: job(1), warm: false })).unwrap();
    console
        .show(&envelope(jobs + 2, BusEvent::JobStarted { job: job(jobs), warm: false }))
        .unwrap();
    let output = String::from_utf8(console.into_inner()).unwrap();
    let last: Vec<&str> = output.lines().rev().take(2).collect();
    assert_eq!(
        last,
        [format!("job    job {jobs} started"), format!("job    {} started", job(1))],
        "the oldest job's name went first, and it is shown by its id"
    );
}

#[tokio::test(start_paused = true)]
async fn following_prints_until_the_bus_stops_and_says_when_it_lagged() {
    let (bus, handle) = bus::bounded(NonZeroUsize::new(4).unwrap());
    let mut events = handle.subscribe();
    let coding = job(1);
    let emitted = [
        accepted(coding, "the tests", JobKind::Coding),
        heard("how are the tests going"),
        says("Still running."),
        narration(coding, "Compiling."),
        narration(coding, "Running."),
        BusEvent::MuteChanged { muted: true },
        says("All green."),
    ];
    for (seq, event) in (1..).zip(emitted) {
        bus.publish(envelope(seq, Effect::Emit(event)));
    }
    drop(bus);

    let mut console = Console::new(Vec::new());
    let (_nothing, mut screen) = watch::channel(Screen::default());
    console.follow(&mut events, &mut screen).await.unwrap();
    let output = String::from_utf8(console.into_inner()).unwrap();
    let lines: Vec<String> = output.lines().map(str::to_owned).collect();
    assert_eq!(
        lines,
        [
            "eileen starting: speech and the brain load first, up to a minute".to_owned(),
            "lagged events the console missed: 3".to_owned(),
            format!("job    {coding}: Compiling."),
            format!("job    {coding}: Running."),
            "says   All green.".to_owned(),
        ],
        "the gap first, then what the bus still kept, with the job by id since its name was missed"
    );
}

/// An output that goes away at the first thing Eileen says.
struct Closed;

impl Write for Closed {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.starts_with(b"says") { Err(io::ErrorKind::BrokenPipe.into()) } else { Ok(buf.len()) }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[tokio::test(start_paused = true)]
async fn an_output_that_refuses_a_line_ends_the_view_with_the_error() {
    let (bus, handle) = bus::bounded(NonZeroUsize::new(4).unwrap());
    let mut events = handle.subscribe();
    let emitted = [BusEvent::MuteChanged { muted: true }, says("Hello."), says("Still here.")];
    for (seq, event) in (1..).zip(emitted) {
        bus.publish(envelope(seq, Effect::Emit(event)));
    }

    // The bus is still running, so a view that went on past the refused line would wait.
    let mut console = Console::new(Closed);
    let (_nothing, mut screen) = watch::channel(Screen::default());
    let ended = timeout(Duration::from_secs(60), console.follow(&mut events, &mut screen))
        .await
        .expect("the view stopped at the refused line");
    let ConsoleError::Write(error) = ended.unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::BrokenPipe, "the output's own error");
    let left = events.recv().await.expect("the bus is running");
    assert_eq!(left.seq, 3, "the view stopped at the first line it could not write");
    drop(bus);
}
