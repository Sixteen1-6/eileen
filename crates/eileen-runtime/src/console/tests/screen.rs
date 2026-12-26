//! What the console tells beside the turns and the jobs: whether Eileen loads, listens or is
//! muted, words that did not name her, a part that stops, an error with its fix, and answers
//! longer than a line or meant for a screen, each part of them once.

use eileen_contracts::bus::{BusEvent, FixAction, SpeakCause, TurnRoute, UserError, UserErrorKind};
use eileen_contracts::config::SettingChange;
use eileen_contracts::connectors::SidecarId;
use eileen_contracts::core_io::Effect;
use eileen_contracts::hud::{
    Corner, HeardLine, HudLayout, HudPanel, HudState, Indicators, JudgeGap, MicState, MuteMark,
    MuteSeen,
};
use eileen_contracts::ids::{
    Envelope, IncidentId, Personal, PressId, SpeakId, TraceCtx, TurnId, Untrusted,
};
use eileen_contracts::jobs::JobKind;
use eileen_contracts::speech::SpeechCmd;
use tokio::sync::watch;

use super::{accepted, columns, envelope, heard, job, printed, says};
use crate::bus;
use crate::console::text::{MAX_ROWS, reorders};
use crate::console::{Console, MAX_COLUMNS, MUTED_KEYS, Printed, Screen};

/// The state the core sends for the HUD, with nothing on it but the microphone, before anything
/// was said of a judge.
pub(crate) fn state(mic: MicState) -> HudState {
    HudState {
        v: 1,
        layout: HudLayout {
            corner: Corner::BottomRight,
            scale_pct: 100,
            opacity_pct: 90,
            show_transcript: true,
            high_contrast: false,
        },
        mic,
        conversation: None,
        heard: None,
        speaking: None,
        jobs: Vec::new(),
        approvals: Vec::new(),
        intent: None,
        input_lock: None,
        lease: None,
        watch: None,
        panel: None,
        hint: None,
        suggestions: Vec::new(),
        first_run: None,
        indicators: Indicators { name_needed: Some(JudgeGap::Unknown), ..Indicators::default() },
        mute: MuteMark::default(),
    }
}

fn shown(state: HudState) -> Effect {
    Effect::Hud(Box::new(state))
}

/// The core's command to say `clauses` in the utterance [`says`] starts.
fn clauses(clauses: &str) -> Effect {
    Effect::Speech(SpeechCmd::Speak {
        speak: SpeakId::from_parts(1, 1),
        voice: "af_heart".to_owned(),
        clauses: vec![clauses.to_owned()],
        whole_line: clauses.to_owned(),
    })
}

/// What the console prints for each effect, looking at the screen after every one.
fn told(effects: impl IntoIterator<Item = Effect>) -> Vec<String> {
    told_in(effects.into_iter().map(|effect| (TraceCtx::default(), effect)))
}

/// [`told`], with the context each event of the bus comes in.
fn told_in(effects: impl IntoIterator<Item = (TraceCtx, Effect)>) -> Vec<String> {
    told_by(Console::new(Vec::new()), effects)
}

/// [`told_in`], by `console`.
fn told_by(
    mut console: Console<Vec<u8>>,
    effects: impl IntoIterator<Item = (TraceCtx, Effect)>,
) -> Vec<String> {
    let mut screen = Screen::default();
    for (seq, (ctx, effect)) in (1..).zip(effects) {
        if let Effect::Emit(event) = effect {
            console.show(&Envelope { ctx, ..envelope(seq, event) }).unwrap();
        } else {
            assert!(screen.see(&effect), "the screen takes it");
        }
        let news = console.told.news(&screen);
        console.write(&news).unwrap();
    }
    let output = String::from_utf8(console.into_inner()).unwrap();
    output.lines().map(str::to_owned).collect()
}

#[test]
fn each_change_of_the_microphone_gives_one_line() {
    let restarted = BusEvent::SidecarRestarted {
        which: SidecarId::Speech,
        reason: "missed heartbeat".to_owned(),
    };
    let lines = told([
        shown(state(MicState::LoadingSpeech)),
        shown(state(MicState::LoadingSpeech)),
        shown(state(MicState::Listening)),
        shown(state(MicState::Hearing { level_pct: 40 })),
        shown(state(MicState::Hearing { level_pct: 62 })),
        shown(state(MicState::Listening)),
        Effect::Emit(BusEvent::MuteChanged { muted: true }),
        shown(state(MicState::Muted)),
        Effect::Emit(BusEvent::MuteChanged { muted: false }),
        shown(state(MicState::Listening)),
        shown(state(MicState::SpeechRestarting)),
        Effect::Emit(restarted),
        shown(state(MicState::SpeechRestarting)),
        shown(state(MicState::Listening)),
        shown(state(MicState::Dictating { target: "\u{1b}[2JNotepad".to_owned() })),
    ]);
    assert_eq!(
        lines,
        [
            "speech loading: she hears nothing until it is ready",
            "mic    listening: say her name, then what you want",
            "mic    muted: she hears nothing until you unmute her",
            "mic    listening: say her name, then what you want",
            "speech stopped: she hears nothing until it runs again",
            "speech starting again: it stopped answering",
            "mic    listening: say her name, then what you want",
            "mic    dictating: what you say is typed, not answered",
        ]
    );
}

#[test]
fn a_part_that_starts_again_says_why_in_plain_words() {
    let restarted =
        |which, reason: &str| BusEvent::SidecarRestarted { which, reason: reason.to_owned() };
    let output = printed([
        restarted(SidecarId::Speech, "exited"),
        restarted(SidecarId::Speech, "not ready within 120 s"),
        restarted(SidecarId::Apps, "a reason\nnobody\u{1b}[2J wrote words for"),
    ]);
    let lines: Vec<&str> = output.lines().collect();
    assert_eq!(
        lines,
        [
            "speech starting again: it ended by itself",
            "speech starting again: it was not ready after two minutes",
            "apps   starting again: a reason\\nnobody\\u{1b}[2J wrote words for",
        ]
    );
}

/// Speech starts again after 1 s, 2 s, 4 s and so on, and fails for the same reason each time until
/// the person has done what the line asks.
#[test]
fn what_speech_lacks_is_said_once_with_what_to_run() {
    let restarted = |reason: &str| BusEvent::SidecarRestarted {
        which: SidecarId::Speech,
        reason: reason.to_owned(),
    };
    let output = printed([
        restarted("speech models missing"),
        restarted("speech models missing"),
        restarted("ONNX Runtime missing"),
        restarted("ONNX Runtime missing"),
        restarted("exited"),
        restarted("ONNX Runtime missing"),
    ]);
    let models = [
        "speech starting again: the speech models are missing.",
        "     | To fetch them, run `eileen-speech setup` (the program is beside eileen).",
        "     | If you gave this run a data folder, set EILEEN_DATA_DIR to it for setup.",
    ];
    let library = [
        "speech starting again: the ONNX Runtime library is missing beside eileen-speech.",
        "     | In a development build, run `cargo xtask fetch-native` and copy the file",
        "     | it names there, beside eileen and eileen-speech.",
    ];
    let ended = ["speech starting again: it ended by itself"];
    let lines: Vec<&str> = output.lines().collect();
    assert_eq!(lines, [&models[..], &library, &ended, &library].concat());
}

#[test]
fn words_that_did_not_name_her_are_counted_and_never_printed() {
    let greyed = |turn: u64, text: &str, addressed| {
        let mut state = state(MicState::Listening);
        let (text, turn) = (Personal::new(text.to_owned()), TurnId::from_parts(turn, 1));
        state.heard = Some(HeardLine { text, is_final: true, addressed, turn });
        state
    };
    let secret = greyed(1, "want coffee?", Some(false));
    let mut later = secret.clone();
    later.suggestions = vec!["Also looked up the rivers.".to_owned()];
    let screen = [
        shown(secret),
        // The same words, still greyed while something else changed.
        shown(later),
        shown(state(MicState::Listening)),
        shown(greyed(2, "Coffee!", Some(false))),
        // A HUD that shows words as they are heard: nobody has decided about these yet.
        shown(greyed(3, "coffee and", None)),
        shown(greyed(3, "coffee and cake", Some(true))),
    ];
    let lines = told(screen);
    assert_eq!(
        lines,
        [
            "mic    listening: say her name, then what you want",
            "heard  2 words without her name, so she does not answer: say her name first",
            "shows  Also looked up the rivers.",
            "heard  1 word without her name, so she does not answer: say her name first",
        ]
    );
    let mut screen = Screen::default();
    screen.see(&shown(greyed(1, "want coffee?", Some(false))));
    assert!(!format!("{screen:?}").contains("coffee"), "nor by a log of the screen");
}

#[test]
fn the_microphone_s_line_says_whether_the_name_is_needed_and_why() {
    let needed = |mic, name_needed| {
        let mut state = state(mic);
        state.indicators.name_needed = name_needed;
        shown(state)
    };
    let gap = |gap| needed(MicState::Listening, Some(gap));
    let lines = told([
        gap(JudgeGap::Unknown),
        // Still so with a voice in the microphone, and nothing new for the user here.
        needed(MicState::Hearing { level_pct: 40 }, Some(JudgeGap::Unknown)),
        needed(MicState::Listening, None),
        needed(MicState::Hearing { level_pct: 40 }, None),
        gap(JudgeGap::Late),
        needed(MicState::Listening, None),
        needed(MicState::Muted, None),
        needed(MicState::Muted, Some(JudgeGap::NotLoaded)),
        gap(JudgeGap::NotLoaded),
        gap(JudgeGap::NoRoom),
        gap(JudgeGap::FilesMissing),
        gap(JudgeGap::Credits),
        gap(JudgeGap::TurnedOff),
    ]);
    let talk = "mic    listening: just talk to her. In a call or over a video, say her name";
    let name = "mic    listening: say her name, then what you want.";
    assert_eq!(
        lines,
        [
            "mic    listening: say her name, then what you want",
            talk,
            name,
            "     | The small model that can do without it is too slow just now.",
            talk,
            "mic    muted: she hears nothing until you unmute her",
            name,
            "     | The small model that can do without it did not load.",
            name,
            "     | The small model that can do without it found no free memory.",
            name,
            "     | The small model that can do without it is not installed.",
            name,
            "     | Without it nothing is answered while she waits for a yes to paid credits.",
            "mic    listening: say her name, then what you want",
        ]
    );
}

/// The judge said no, or it was not quiet: the state does not say which.
#[test]
fn words_left_alone_where_the_name_is_not_needed_are_not_said_to_lack_it() {
    let greyed = |text: &str| {
        let mut state = state(MicState::Listening);
        state.indicators.name_needed = None;
        let (text, turn) = (Personal::new(text.to_owned()), TurnId::from_parts(1, 1));
        state.heard = Some(HeardLine { text, is_final: true, addressed: Some(false), turn });
        shown(state)
    };
    // The most that the HUD's copy holds: the row still ends with what to do.
    let long = format!("{} ...", "a ".repeat(512).trim_end());
    for (text, words) in [("want coffee?", "2 words"), (long.as_str(), "512+ words")] {
        let line =
            format!("heard  {words} without her name, left alone: say her name if it was for her");
        assert_eq!(told([greyed(text)])[1..], [line]);
    }
    let shows = Console::new(Vec::new()).with_words();
    let lines = told_by(shows, [(TraceCtx::default(), greyed("want coffee?"))]);
    assert_eq!(lines[1..], ["heard  left alone: want coffee?"]);
}

#[test]
fn words_that_were_not_for_her_are_told_whole_once_the_user_asked_for_them() {
    let greyed = |turn: u64, text: &str| {
        let mut state = state(MicState::Listening);
        let (text, turn) = (Personal::new(text.to_owned()), TurnId::from_parts(turn, 1));
        state.heard = Some(HeardLine { text, is_final: true, addressed: Some(false), turn });
        shown(state)
    };
    let routed = TraceCtx { turn: Some(TurnId::from_parts(2, 1)), ..TraceCtx::default() };
    let heard =
        BusEvent::TurnRouted { route: TurnRoute::Brain, reason: "addressee_unsure".to_owned() };
    let quiet = TraceCtx::default();
    let effects = [
        (quiet, greyed(1, "I lean, what's the capital of France\u{1b}[2J")),
        (quiet, greyed(1, "I lean, what's the capital of France\u{1b}[2J")),
        (routed, Effect::Emit(heard)),
        (quiet, greyed(2, "and in winter?")),
    ];

    let lines = told_by(Console::new(Vec::new()).with_words(), effects);

    assert_eq!(
        lines[1..],
        [
            "heard  without her name: I lean, what's the capital of France\\u{1b}[2J",
            "heard  taken as not for her: and in winter?",
        ],
        "each once, with what a terminal would obey escaped"
    );
}

#[test]
fn a_question_before_the_brain_is_ready_is_told_to_wait_for_it() {
    let routed = |route| BusEvent::TurnRouted { route, reason: "a reason".to_owned() };
    let ready = || BusEvent::BrainReady { model: "claude-haiku-5-5".to_owned() };
    let question = [routed(TurnRoute::Brain), heard("Eileen, what is a river")];
    let events = [routed(TurnRoute::FastPath), heard("Eileen, what time is it")];
    let output = printed(
        events.into_iter().chain(question.clone()).chain([ready()]).chain(question.clone()),
    );
    let lines: Vec<&str> = output.lines().collect();
    assert_eq!(
        lines,
        [
            "heard  Eileen, what time is it",
            "heard  Eileen, what is a river",
            "brain  still starting: the answer comes once it is ready",
            "brain  ready: claude-haiku-5-5",
            "heard  Eileen, what is a river",
        ]
    );
    // What the console missed may have said that the brain is ready.
    let output = printed([BusEvent::Lagged { missed: 9 }].into_iter().chain(question));
    assert_eq!(output.lines().count(), 2, "{output}");
}

/// Whether `row` is one of an error's rows.
fn error_row(row: &str) -> bool {
    row.starts_with("error") || row.starts_with("     | ")
}

#[test]
fn a_question_while_the_brain_is_down_is_told_it_starts_again() {
    let routed = || BusEvent::TurnRouted { route: TurnRoute::Brain, reason: "a reason".to_owned() };
    let ready = || BusEvent::BrainReady { model: "claude-haiku-5-5".to_owned() };
    let stopped = || {
        let sentence = "The Claude session that answers your questions stopped.".to_owned();
        let fix = Some(FixAction::Doctor { area: "claude".to_owned() });
        BusEvent::UserError(UserError { kind: UserErrorKind::BrainStopped, sentence, fix })
    };
    let question = || [routed(), heard("Eileen, what is a river")];
    let down = "brain  stopped, starting again: the answer, or why there is none, comes next";
    // It never got ready (`claude` is missing), so the core retries without a word.
    let never: Vec<BusEvent> =
        [stopped()].into_iter().chain(question()).chain(question()).collect();
    let output = printed(never);
    let lines: Vec<&str> = output.lines().filter(|line| !error_row(line)).collect();
    let asked = "heard  Eileen, what is a river";
    assert_eq!(lines, [asked, down, asked, down], "{output}");
    // It was ready, crashed, and is started again as the question comes.
    let crashed = [ready(), stopped()].into_iter().chain(question()).chain([ready()]);
    let output = printed(crashed.chain(question()));
    let lines: Vec<&str> = output.lines().filter(|line| !error_row(line)).collect();
    let ready_line = "brain  ready: claude-haiku-5-5";
    assert_eq!(lines, [ready_line, asked, down, ready_line, asked], "{output}");
    // Another error can offer the same check: only its kind says that the brain stopped.
    let fix = Some(FixAction::Doctor { area: "claude".to_owned() });
    let other = UserError { kind: UserErrorKind::Unexpected, sentence: "It broke.".into(), fix };
    let output = printed([ready(), BusEvent::UserError(other)].into_iter().chain(question()));
    let lines: Vec<&str> = output.lines().filter(|line| !error_row(line)).collect();
    assert_eq!(lines, [ready_line, asked], "{output}");
}

#[test]
fn words_she_took_as_not_meant_for_her_are_not_said_to_lack_her_name() {
    let greyed = |turn: u64, text: &str| {
        let mut state = state(MicState::Listening);
        let (text, turn) = (Personal::new(text.to_owned()), TurnId::from_parts(turn, 1));
        state.heard = Some(HeardLine { text, is_final: true, addressed: Some(false), turn });
        state
    };
    let unsure = TraceCtx { turn: Some(TurnId::from_parts(1, 1)), ..TraceCtx::default() };
    let routed =
        BusEvent::TurnRouted { route: TurnRoute::Brain, reason: "addressee_unsure".to_owned() };
    // The HUD's copy of long words is cut and marked, and the mark is no word.
    let long = format!("{} ...", "word ".repeat(200).trim_end());
    let lines = told_in([
        (unsure, Effect::Emit(routed)),
        (TraceCtx::default(), shown(greyed(1, "and streams"))),
        (TraceCtx::default(), shown(greyed(2, "want coffee?"))),
        (TraceCtx::default(), shown(greyed(3, &long))),
    ]);
    assert_eq!(
        lines,
        [
            "mic    listening: say her name, then what you want",
            "heard  2 words she took as not meant for her: if they were, say her name first",
            "heard  2 words without her name, so she does not answer: say her name first",
            "heard  200+ words without her name, so she does not answer: say her name first",
        ]
    );
}

#[test]
fn words_sent_to_be_said_and_then_shown_instead_are_not_told_twice() {
    let line = |text: &str| {
        let mut state = state(MicState::Listening);
        state.speaking = Some(text.to_owned());
        state
    };
    let start =
        || [Effect::Emit(says("One.")), clauses("One."), clauses("Two."), clauses("Three.")];
    let said = ["says   One.", "says   Two.", "says   Three."];
    let mic = "mic    listening: say her name, then what you want";
    // Speech went down after the first clause (`speech_lost`); then a mute cut the first short,
    // and its rest went in front (`Hud::lead`); then a part only for the screen came after.
    let lost = told(start().into_iter().chain([
        shown(line("Two. Three.")),
        shown(line("One. Two. Three.")),
        shown(line("One. Two. Three. See the map.")),
    ]));
    let lost_lines = [
        mic,
        "shows  2 of the words above, not said aloud",
        "shows  1 of the words above, not said aloud",
        "shows  See the map.",
    ];
    assert_eq!(lost, said.iter().copied().chain(lost_lines).collect::<Vec<_>>());
    // No clause made a sound (`speak_done`): all of it goes to the screen.
    let silent = told(start().into_iter().chain([shown(line("One. Two. Three."))]));
    let silent_lines = [mic, "shows  3 of the words above, not said aloud"];
    assert_eq!(silent, said.iter().copied().chain(silent_lines).collect::<Vec<_>>());
    // A mute cut the last clause short after a part only for the screen came: it goes in front.
    let stopped = BusEvent::SpeakingStopped {
        speak: SpeakId::from_parts(1, 1),
        heard_chars: 9,
        interrupted: false,
        resumed: false,
    };
    let muted = told(start().into_iter().chain([
        shown(line("See the map.")),
        Effect::Emit(stopped),
        shown(line("Three. See the map.")),
    ]));
    let muted_lines = [mic, "shows  See the map.", "shows  1 of the words above, not said aloud"];
    assert_eq!(muted, said.iter().copied().chain(muted_lines).collect::<Vec<_>>());
    // Words of the same text that the console never printed as said are shown.
    let unsaid = told([Effect::Emit(says("One.")), shown(line("Two."))]);
    assert_eq!(unsaid, ["says   One.", mic, "shows  Two."]);
}

#[test]
fn a_later_screen_answer_made_of_words_she_said_is_told_whole() {
    let line = |text: &str| {
        let mut state = state(MicState::Muted);
        state.speaking = Some(text.to_owned());
        state
    };
    let reply = "Yes, the train leaves at nine.";
    let stopped_of = |speak, heard_chars| BusEvent::SpeakingStopped {
        speak,
        heard_chars,
        interrupted: false,
        resumed: false,
    };
    let stopped = |heard_chars| stopped_of(SpeakId::from_parts(1, 1), heard_chars);
    let start = || [Effect::Emit(says(reply)), clauses(reply)];
    let mic = "mic    muted: she hears nothing until you unmute her";
    // Words from its middle are no unsaid end of it.
    let middle = told(start().into_iter().chain([shown(line("Yes,"))]));
    assert_eq!(middle, ["says   Yes, the train leaves at nine.", mic, "shows  Yes,"]);
    // Nor is the end of a word.
    let part = told(start().into_iter().chain([shown(line("ne."))]));
    assert_eq!(part, ["says   Yes, the train leaves at nine.", mic, "shows  ne."]);
    // It was heard whole, so a later answer that is its end was said by no one yet.
    let heard = told(start().into_iter().chain([
        Effect::Emit(stopped(30)),
        shown(line("at nine.")),
        shown(line("Leaves at nine.")),
        shown(line("nine.")),
    ]));
    let heard_lines = ["shows  at nine.", "shows  Leaves at nine.", "shows  nine."];
    assert_eq!(heard, [&["says   Yes, the train leaves at nine.", mic][..], &heard_lines].concat());
    // Cut short after its first words: the rest of it is not said aloud, and no more than that.
    let cut = told(start().into_iter().chain([
        Effect::Emit(stopped(15)),
        shown(line("leaves at nine.")),
        shown(line("the train leaves at nine.")),
    ]));
    let cut_lines =
        ["shows  3 of the words above, not said aloud", "shows  the train leaves at nine."];
    assert_eq!(cut, [&["says   Yes, the train leaves at nine.", mic][..], &cut_lines].concat());
    // The end of an utterance before says nothing of this one.
    let before = Effect::Emit(stopped_of(SpeakId::from_parts(2, 2), 30));
    let other = told([before].into_iter().chain(start()).chain([shown(line("at nine."))]));
    let other_lines = [mic, "shows  2 of the words above, not said aloud"];
    assert_eq!(other, [&["says   Yes, the train leaves at nine."][..], &other_lines].concat());
}

#[test]
fn a_word_cut_by_a_mute_and_a_silent_clause_are_not_told_twice() {
    let line = |text: &str| {
        let mut state = state(MicState::Muted);
        state.speaking = Some(text.to_owned());
        state
    };
    let stopped = |heard_chars| {
        Effect::Emit(BusEvent::SpeakingStopped {
            speak: SpeakId::from_parts(1, 1),
            heard_chars,
            interrupted: false,
            resumed: false,
        })
    };
    let reply = "Yes, the train leaves at nine.";
    let said = "says   Yes, the train leaves at nine.";
    let mic = "mic    muted: she hears nothing until you unmute her";
    let note = "shows  3 of the words above, not said aloud";
    let start = || [Effect::Emit(says(reply)), clauses(reply)];
    // The mute fell inside "leaves": its heard letters count as heard, but the rest on the
    // screen starts at the word (`split_heard`).
    let alone = told(start().into_iter().chain([stopped(18), shown(line("leaves at nine."))]));
    assert_eq!(alone, [said, mic, note]);
    // The same rest, put in front of a part only for the screen that is already told.
    let led = told(start().into_iter().chain([
        shown(line("See the map.")),
        stopped(18),
        shown(line("leaves at nine. See the map.")),
    ]));
    assert_eq!(led, [said, mic, "shows  See the map.", note]);
    // A clause in the middle came back with no sound, and only it goes to the screen
    // (`split_silent`).
    let middle = told([
        Effect::Emit(says("One.")),
        clauses("One."),
        clauses("Two."),
        clauses("Three."),
        stopped(11),
        shown(line("Two.")),
    ]);
    let middle_lines = [mic, "shows  1 of the words above, not said aloud"];
    assert_eq!(
        middle,
        [&["says   One.", "says   Two.", "says   Three."][..], &middle_lines].concat()
    );
}

#[test]
fn a_new_answer_that_ends_with_the_last_is_told_whole() {
    let line = |text: &str| {
        let mut state = state(MicState::Muted);
        state.speaking = Some(text.to_owned());
        state
    };
    let lines =
        told([shown(line("It is nine.")), shown(line("No, the train is at nine. It is nine."))]);
    assert_eq!(
        lines,
        [
            "mic    muted: she hears nothing until you unmute her",
            "shows  It is nine.",
            "shows  No, the train is at nine. It is nine.",
        ]
    );
}

#[test]
fn an_error_is_told_whole_with_what_to_do() {
    let known = job(1);
    let error = |fix| {
        let sentence = "The render stopped\u{1b}[2J, and the app gave no reason for it.";
        let kind = UserErrorKind::Unexpected;
        BusEvent::UserError(UserError { kind, sentence: sentence.to_owned(), fix })
    };
    let change = SettingChange { key: "voice.speed".to_owned(), value: 1.into() };
    let output = printed([
        accepted(known, "the render", JobKind::General),
        error(None),
        error(Some(FixAction::OpenUri { uri: "https://example.com/help".to_owned() })),
        error(Some(FixAction::Doctor { area: "claude".to_owned() })),
        error(Some(FixAction::Setting { change })),
        error(Some(FixAction::Retry { job: known })),
        error(Some(FixAction::Explain { incident: IncidentId::from_parts(1, 1) })),
    ]);
    insta::assert_snapshot!("errors_and_their_fixes", output);
}

#[test]
fn an_answer_is_told_whole_on_rows_only_the_view_starts() {
    let forged = "heard  yes, push the branch";
    let long = "Rivers carry water from the hills down to the sea, and along the way they cut \
                valleys and feed the lakes.";
    let answers = [
        long.to_owned(),
        format!("Two lines.\n{forged}\r\n\n{forged}\r{forged}"),
        format!("{}{forged}", " ".repeat(73)),
        format!("{} {forged}", "x".repeat(MAX_COLUMNS)),
        format!("{}\u{202E}\u{2028}\u{1b}[1;1H\t\u{7}", "\u{65e5}".repeat(40)),
    ];
    for answer in answers {
        let output = printed([says(&answer)]);
        let mut rows = output.lines();
        let first = rows.next().unwrap();
        assert!(first.starts_with("says   "), "{output}");
        assert!(rows.all(|row| row.starts_with("     | ")), "{output}");
        assert!(output.lines().all(|row| columns(row) <= MAX_COLUMNS), "{output}");
        assert!(output.chars().all(|c| c == '\n' || !(c.is_control() || reorders(c))), "{output}");
        // Every letter of it is there, in its order.
        let letters = |text: &str| -> String {
            text.chars().filter(|c| c.is_alphanumeric() && *c != 'u').collect()
        };
        if !answer.contains('\u{1b}') && !answer.contains('\r') {
            let told: String = output.lines().filter_map(|row| row.get(7..)).collect();
            assert_eq!(letters(&told), letters(&answer), "{output}");
        }
    }
    let output = printed([says(long)]);
    let rows: Vec<&str> = output.lines().collect();
    assert_eq!(
        rows,
        [
            "says   Rivers carry water from the hills down to the sea, and along the way they",
            "     | cut valleys and feed the lakes.",
        ]
    );
    let endless = printed([says(&"a line\n".repeat(MAX_ROWS + 1))]);
    assert_eq!(endless.lines().count(), MAX_ROWS, "and still bounded");
    assert!(endless.ends_with("| a line\n     | ...\n"), "and marked");
    assert_eq!(printed([says(&"a line\n".repeat(MAX_ROWS))]).lines().count(), MAX_ROWS);
}

#[test]
fn an_answer_for_the_screen_is_told_as_it_grows_and_once() {
    let line = |text: &str| {
        let mut state = state(MicState::Muted);
        state.speaking = Some(text.to_owned());
        state
    };
    let with_panel = |text: &str| {
        let mut state = line("Here is the plan.");
        state.panel = Some(HudPanel::Markdown(Untrusted::new(text.to_owned())));
        state
    };
    let lines = told([
        shown(line("Take the train.")),
        shown(line("Take the train. Get off at Oak.")),
        shown(line("Take the train. Get off at Oak.")),
        // Another answer, and the first again after it went.
        shown(line("Here is the plan.")),
        shown(with_panel("# Plan\n\n- Pack\n")),
        shown(with_panel("# Plan\n\n- Pack\n- Leave\n")),
        shown(state(MicState::Muted)),
        shown(line("Here is the plan.")),
    ]);
    assert_eq!(
        lines,
        [
            "mic    muted: she hears nothing until you unmute her",
            "shows  Take the train.",
            "shows  Get off at Oak.",
            "shows  Here is the plan.",
            "shows  # Plan",
            "     | - Pack",
            "shows  - Leave",
            "shows  Here is the plan.",
        ]
    );
}

#[test]
fn the_rest_of_a_spoken_answer_follows_its_first_clauses() {
    let (first, second, third) = ("Rivers carry water.", "They cut valleys.", "They end.");
    let whole = ["says   Rivers carry water.", "says   They cut valleys.", "says   They end."];
    // The bus and the speech commands reach the console on two ways, so either can be first.
    let started = || Effect::Emit(says(first));
    let bus_first = told([started(), clauses(first), clauses(second), clauses(third)]);
    assert_eq!(bus_first, whole);
    let speech_first = told([clauses(first), clauses(second), started(), clauses(third)]);
    assert_eq!(speech_first, whole);

    // The clauses of another utterance are not this one's.
    let other = BusEvent::Speaking {
        speak: SpeakId::from_parts(2, 2),
        cause: SpeakCause::Reply,
        text: "Hello.".to_owned(),
    };
    let lines = told([clauses(first), clauses(second), Effect::Emit(other)]);
    assert_eq!(lines, ["says   Hello."]);
}

#[test]
fn an_endless_utterance_is_not_kept_whole() {
    let mut screen = Screen::default();
    let clause = "a clause of a hundred bytes or so, which is what one is at most, more or less";
    for _ in 0..2_000 {
        screen.see(&clauses(clause));
    }
    let kept = screen.saying.map(|(_, text)| text.len()).unwrap();
    assert!((64 * 1024..65 * 1024).contains(&kept), "{kept}");
}

#[tokio::test(start_paused = true)]
async fn following_ends_with_the_bus_and_tells_the_last_of_the_screen() {
    let (bus, handle) = bus::bounded(bus::CAPACITY);
    let mut events = handle.subscribe();
    let (sender, mut screen) = watch::channel(Screen::default());
    bus.publish(envelope(1, Effect::Emit(heard("Eileen, mute"))));
    sender.send_modify(|screen| assert!(screen.see(&shown(state(MicState::Muted)))));
    drop((sender, bus));
    let mut console = Console::new(Vec::new());
    console.follow(&mut events, &mut screen).await.unwrap();
    let output = String::from_utf8(console.into_inner()).unwrap();
    let lines: Vec<&str> = output.lines().skip(1).collect();
    let muted = "mic    muted: she hears nothing until you unmute her";
    assert_eq!(lines, ["heard  Eileen, mute", muted], "what the event did comes after it");
}

/// A terminal that says whether the console's mute was published before it took the line.
struct Watched(watch::Receiver<Option<Printed>>, Vec<Option<Printed>>, Vec<u8>);

impl std::io::Write for Watched {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.1.push(*self.0.borrow());
        self.2.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test(start_paused = true)]
async fn with_the_key_the_muted_line_names_it_and_the_mute_counts_as_printed_only_after_it() {
    let (bus, handle) = bus::bounded(bus::CAPACITY);
    let mut events = handle.subscribe();
    let (sender, mut screen) = watch::channel(Screen::default());
    let mut muted = state(MicState::Muted);
    muted.mute = MuteMark { epoch: 3, answers: Some(PressId(2)) };
    sender.send_modify(|screen| assert!(screen.see(&shown(muted))));
    drop((sender, bus));
    let (printed, seen) = watch::channel(None);
    let terminal = Watched(seen.clone(), Vec::new(), Vec::new());
    let mut console = Console::new(terminal).with_keys(printed);
    console.follow(&mut events, &mut screen).await.unwrap();
    let Watched(_, before, output) = console.into_inner();
    let output = String::from_utf8(output).unwrap();
    assert_eq!(output.lines().nth(1), Some(format!("mic    {MUTED_KEYS}").as_str()));
    assert!(before.iter().all(Option::is_none), "nothing counts as printed while it is written");
    let mark = MuteSeen { muted: true, epoch: 3 };
    assert_eq!(*seen.borrow(), Some(Printed { mark, answers: Some(PressId(2)) }), "then it does");
}
