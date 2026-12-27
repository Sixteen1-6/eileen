use eileen_contracts::ids::MonoTime;
use serde_json::json;

use super::methods::{Hello, LoadProject, Method, ProjectsRecent, SetTimeline, Timelines, Version};
use super::{
    Answer, Bridge, Code, Failure, MAX_LINE_BYTES, MAX_MESSAGE_CHARS, MAX_WAITING, Noise, NotTaken,
    RequestId, START_NS, STUCK_NS, Step,
};
use crate::resolve;

mod random;

const SECOND: u64 = 1_000_000_000;
const READY: &[u8] = b"{\"ready\":1}\n";

/// When a request that waits long enough has to be sent.
const LATER: MonoTime = MonoTime(1_000 * SECOND);

fn at(seconds: u64) -> MonoTime {
    MonoTime(seconds * SECOND)
}

/// One whose process has started at zero and is ready.
fn ready() -> Bridge {
    let mut bridge = Bridge::default();
    assert_eq!(bridge.started(at(0)), None);
    assert_eq!(bridge.on_line(READY), Ok(None));
    bridge
}

fn written(line: &str) -> Step {
    Step::Write(line.to_owned())
}

/// A request that ends without an answer from the bridge.
fn ended(id: RequestId, failure: Failure) -> Answer {
    Answer { id, late: false, outcome: Err(failure) }
}

#[test]
fn a_request_goes_out_once_the_one_before_is_answered() {
    let mut bridge = ready();
    let first = bridge.send(&Timelines, LATER).unwrap();
    let second = bridge.send(&ProjectsRecent, LATER).unwrap();
    assert_eq!(bridge.step(at(1)), written("1\ttimelines\n"));
    assert_eq!(bridge.step(at(1)), Step::Wait(Some(at(11))), "the second waits for its turn");
    let result = json!({ "names": ["Cut 1"], "current": "Cut 1" });
    let line = format!("{}\n", json!({ "id": 1, "result": result }));
    let answer = Answer { id: first, late: false, outcome: Ok(result) };
    assert_eq!(bridge.on_line(line.as_bytes()), Ok(Some(answer)));
    assert_eq!(bridge.step(at(2)), written("2\tprojects_recent\n"));
    let line = br#"{"error":{"message":"none is open","code":"no_project"},"id":2}"#;
    let refused = Failure::Refused { code: Code::NoProject, message: "none is open".to_owned() };
    assert_eq!(bridge.on_line(line), Ok(Some(ended(second, refused))));
    assert_eq!(bridge.step(at(2)), Step::Wait(None), "nothing is left to do");
}

#[test]
fn nothing_goes_out_before_the_bridge_is_ready() {
    let mut bridge = Bridge::default();
    let hello = bridge.send(&Hello, at(30)).unwrap();
    assert_eq!(bridge.step(at(0)), Step::Wait(Some(at(30))), "no process runs");
    bridge.started(at(1));
    assert_eq!(bridge.step(at(10)), Step::Wait(Some(at(21))), "it is starting");
    assert_eq!(bridge.on_line(READY), Ok(None));
    assert_eq!(bridge.step(at(10)), written("1\thello\n"));
    // Its five seconds count from here, not from the slow start.
    assert_eq!(bridge.step(at(14)), Step::Wait(Some(at(15))));
    assert_eq!(bridge.step(at(15)), Step::Ended(ended(hello, Failure::TimedOut)));
}

#[test]
fn a_request_that_waited_too_long_was_never_sent() {
    let mut bridge = ready();
    let load = LoadProject { name: "Holiday".to_owned() };
    bridge.send(&load, LATER).unwrap();
    assert_eq!(bridge.step(at(0)), written("1\tload_project\tHoliday\n"));
    let waits = bridge.send(&SetTimeline { name: "Cut 1".to_owned() }, at(5)).unwrap();
    let patient = bridge.send(&Timelines, LATER).unwrap();
    assert_eq!(bridge.step(at(4)), Step::Wait(Some(at(5))));
    assert_eq!(bridge.step(at(5)), Step::Ended(ended(waits, Failure::NotSent)));
    assert_eq!(bridge.step(at(5)), Step::Wait(Some(at(60))));
    bridge.on_line(br#"{"id":1,"result":{"current":"Holiday"}}"#).unwrap();
    assert_eq!(bridge.step(at(6)), written("3\ttimelines\n"), "its place is not held");
    assert_eq!(bridge.on_line(br#"{"id":2,"result":{}}"#), Err(Noise::NotAsked(2)));
    assert_eq!(bridge.cancel(patient), Some(ended(patient, Failure::Cancelled)));
}

#[test]
fn a_late_answer_is_passed_on_and_frees_the_bridge() {
    let mut bridge = ready();
    let load = bridge.send(&LoadProject { name: "Holiday".to_owned() }, LATER).unwrap();
    bridge.step(at(0));
    bridge.send(&Timelines, LATER).unwrap();
    assert_eq!(bridge.step(at(60)), Step::Ended(ended(load, Failure::TimedOut)));
    // Resolve may still be at it, so nothing else goes out.
    assert_eq!(bridge.step(at(70)), Step::Wait(Some(at(90))));
    let late = bridge.on_line(br#"{"id":1,"result":{"current":"Holiday"}}"#).unwrap().unwrap();
    assert_eq!(late, Answer { id: load, late: true, outcome: Ok(json!({ "current": "Holiday" })) });
    assert_eq!(bridge.step(at(70)), written("2\ttimelines\n"));
}

#[test]
fn a_cancelled_request_is_never_sent_or_ends_as_one_that_may_have_run() {
    let mut bridge = ready();
    let sent = bridge.send(&Timelines, LATER).unwrap();
    let waits = bridge.send(&ProjectsRecent, LATER).unwrap();
    bridge.step(at(0));
    assert_eq!(bridge.cancel(waits), Some(ended(waits, Failure::NotSent)));
    assert_eq!(bridge.cancel(waits), None, "it has ended");
    assert_eq!(bridge.cancel(sent), Some(ended(sent, Failure::Cancelled)));
    assert_eq!(bridge.cancel(sent), None);
    // It keeps the time that it had, and is not reported again when that is up.
    assert_eq!(bridge.step(at(10)), Step::Wait(Some(at(40))));
    let late = bridge.on_line(br#"{"id":1,"result":{}}"#).unwrap().unwrap();
    assert!(late.late);
    assert_eq!(bridge.step(at(10)), Step::Wait(None), "the cancelled one is gone");
}

#[test]
fn a_bridge_that_is_stuck_is_stopped() {
    let start = START_NS / SECOND;
    let mut bridge = Bridge::default();
    bridge.started(at(100));
    assert_eq!(bridge.step(at(100)), Step::Wait(Some(at(100 + start))));
    assert_eq!(bridge.step(at(100 + start)), Step::Stop, "it never said that it is ready");
    assert_eq!(bridge.step(at(101 + start)), Step::Wait(None), "it is told once");
    assert_eq!(bridge.on_line(READY), Ok(None));
    bridge.send(&Timelines, LATER).unwrap();
    assert_eq!(bridge.step(at(101 + start)), Step::Wait(Some(LATER)), "it is to be stopped");
    assert_eq!(bridge.stopped(), None);

    let mut bridge = ready();
    let sent = bridge.send(&Timelines, LATER).unwrap();
    bridge.step(at(0));
    assert_eq!(bridge.step(at(10)), Step::Ended(ended(sent, Failure::TimedOut)));
    let stuck = 10 + STUCK_NS / SECOND;
    assert_eq!(bridge.step(at(stuck - 1)), Step::Wait(Some(at(stuck))));
    assert_eq!(bridge.step(at(stuck)), Step::Stop);
    // An answer that is on the pipe already is still read.
    let late = bridge.on_line(br#"{"id":1,"result":{}}"#).unwrap().unwrap();
    assert_eq!((late.id, late.late), (sent, true));
    assert_eq!(bridge.stopped(), None);
}

#[test]
fn what_waits_goes_to_the_next_bridge_and_what_was_sent_does_not() {
    let mut bridge = ready();
    let sent = bridge.send(&Timelines, LATER).unwrap();
    bridge.send(&ProjectsRecent, LATER).unwrap();
    bridge.step(at(0));
    assert_eq!(bridge.stopped(), Some(ended(sent, Failure::BridgeStopped)));
    assert_eq!(bridge.step(at(1)), Step::Wait(Some(LATER)));
    bridge.started(at(2));
    bridge.on_line(READY).unwrap();
    assert_eq!(bridge.step(at(3)), written("2\tprojects_recent\n"));

    // One that had ended before is reported again, for the journal.
    let id = bridge.send(&Timelines, LATER).unwrap();
    bridge.on_line(br#"{"id":2,"result":{}}"#).unwrap();
    bridge.step(at(4));
    bridge.cancel(id).unwrap();
    let gone = Answer { id, late: true, outcome: Err(Failure::BridgeStopped) };
    assert_eq!(bridge.stopped(), Some(gone));

    // Another process in its place is the end of the one before, and has all its time to start.
    let mut bridge = ready();
    let sent = bridge.send(&Timelines, LATER).unwrap();
    bridge.step(at(0));
    assert_eq!(bridge.started(at(50)), Some(ended(sent, Failure::BridgeStopped)));
    assert_eq!(bridge.step(at(50)), Step::Wait(Some(at(50 + START_NS / SECOND))));
}

#[test]
fn lines_that_answer_nothing_are_passed_over() {
    let mut bridge = ready();
    let id = bridge.send(&Timelines, LATER).unwrap();
    bridge.step(at(0));
    let not_ours = [
        "",
        "\n",
        "fuscript 21.0.1",
        "7",
        "[1,2,3]",
        "{}",
        r#"{"id":"1"}"#,
        r#"{"id":-1}"#,
        r#"{"id":1.5}"#,
        r#"{"ready":"yes"}"#,
    ];
    for line in not_ours {
        assert_eq!(bridge.on_line(line.as_bytes()), Err(Noise::NotOurs), "{line}");
    }
    assert_eq!(bridge.on_line(br#"{"id":9,"result":{}}"#), Err(Noise::NotAsked(9)));
    assert_eq!(bridge.on_line(READY), Ok(None), "it is ready already");
    // Two that speak of no result are still this one's answer.
    for line in [br#"{"id":1}"#.as_slice(), br#"{"id":1,"result":null}"#] {
        let mut bridge = bridge.clone();
        let unreadable = Failure::Unreadable("it holds no result".to_owned());
        assert_eq!(bridge.on_line(line), Ok(Some(ended(id, unreadable))));
    }

    let mut bridge = Bridge::default();
    bridge.started(at(0));
    bridge.send(&Timelines, LATER).unwrap();
    assert_eq!(bridge.on_line(b"{\"ready\":2}"), Err(Noise::OtherProtocol(2)));
    assert_eq!(bridge.step(at(1)), Step::Wait(Some(at(START_NS / SECOND))), "it is not ready");
}

#[test]
fn an_answer_that_is_too_long_ends_its_request() {
    let mut bridge = ready();
    let id = bridge.send(&Timelines, LATER).unwrap();
    let long = vec![b' '; MAX_LINE_BYTES + 1];
    assert_eq!(bridge.on_line(&long), Ok(None), "nothing was asked");
    bridge.step(at(0));
    let mut fits = br#"{"id":1,"result":{}}"#.to_vec();
    fits.resize(MAX_LINE_BYTES, b' ');
    assert!(bridge.clone().on_line(&fits).unwrap().unwrap().outcome.is_ok());
    let answer = bridge.on_line(&long).unwrap().unwrap();
    assert_eq!(answer.id, id);
    assert!(matches!(answer.outcome, Err(Failure::Unreadable(_))));
}

#[test]
fn a_name_with_broken_bytes_is_still_read() {
    let mut bridge = ready();
    bridge.send(&Timelines, LATER).unwrap();
    bridge.step(at(0));
    let answer =
        bridge.on_line(b"{\"id\":1,\"result\":{\"names\":[\"Caf\xe9\"]}}").unwrap().unwrap();
    assert_eq!(Timelines.read(answer.outcome).unwrap().names, ["Caf\u{fffd}"]);
}

#[test]
fn only_so_many_requests_wait() {
    let mut bridge = ready();
    bridge.send(&Timelines, LATER).unwrap();
    bridge.step(at(0));
    let waiting: Vec<_> = (0..MAX_WAITING).map(|_| bridge.send(&Timelines, LATER)).collect();
    assert!(waiting.iter().all(Result::is_ok));
    assert_eq!(bridge.send(&Hello, LATER), Err(NotTaken::Busy));
    bridge.cancel(*waiting[0].as_ref().unwrap());
    assert!(bridge.send(&Hello, LATER).is_ok());
}

#[test]
fn a_failure_says_what_may_have_happened() {
    let refused = |code| Failure::Refused { code, message: String::new() };
    // What it is, whether Resolve may have done it, and whether Resolve was silent.
    let cases = [
        (Failure::NotSent, false, false),
        (Failure::TimedOut, true, true),
        (Failure::Cancelled, true, false),
        (Failure::BridgeStopped, true, true),
        (Failure::Unreadable(String::new()), true, false),
        (Failure::Unconfirmed, true, false),
        (refused(Code::NoResolve), false, true),
        (refused(Code::NoAnswer), true, true),
        (refused(Code::Other), true, false),
        (refused(Code::NoProject), false, false),
        (refused(Code::NoTimeline), false, false),
        (refused(Code::NoItem), false, false),
        (refused(Code::NoJob), false, false),
        (refused(Code::Unsaved), false, false),
        (refused(Code::Playing), false, false),
        (refused(Code::Rendering), false, false),
        (refused(Code::Exists), false, false),
        (refused(Code::Refused), false, false),
        (refused(Code::BadArgument), false, false),
        (refused(Code::UnknownMethod), false, false),
    ];
    for (failure, may_have_run, silence) in cases {
        assert_eq!(failure.may_have_run(), may_have_run, "{failure}");
        assert_eq!(failure.is_silence(), silence, "{failure}");
        // For the gate, only Resolve's own silence says something of Resolve.
        let nothing =
            matches!(failure, Failure::Refused { code: Code::NoResolve | Code::NoAnswer, .. });
        let heard = if nothing { resolve::Hello::Nothing } else { resolve::Hello::NoReply };
        assert_eq!(resolve::Hello::from(Err(failure)), heard);
    }
    let version = "21.0.1".to_owned();
    let ready = resolve::Hello::Ready { version: version.clone() };
    assert_eq!(resolve::Hello::from(Ok(Version { version })), ready);
}

#[test]
fn every_error_of_the_bridge_is_read() {
    let read = |error: serde_json::Value| {
        let mut bridge = ready();
        bridge.send(&Timelines, LATER).unwrap();
        bridge.step(at(0));
        let line = json!({ "id": 1, "error": error }).to_string();
        match bridge.on_line(line.as_bytes()).unwrap().unwrap().outcome {
            Err(Failure::Refused { code, message }) => (code, message),
            other => panic!("{other:?}"),
        }
    };
    let codes = [
        ("no_resolve", Code::NoResolve),
        ("no_project", Code::NoProject),
        ("no_timeline", Code::NoTimeline),
        ("no_item", Code::NoItem),
        ("no_job", Code::NoJob),
        ("unsaved", Code::Unsaved),
        ("playing", Code::Playing),
        ("rendering", Code::Rendering),
        ("exists", Code::Exists),
        ("refused", Code::Refused),
        ("no_answer", Code::NoAnswer),
        ("bad_argument", Code::BadArgument),
        ("unknown_method", Code::UnknownMethod),
        ("script", Code::Other),
    ];
    for (name, code) in codes {
        assert_eq!(read(json!({ "code": name })), (code, String::new()));
    }
    let long = "é".repeat(MAX_MESSAGE_CHARS + 1);
    let (code, message) = read(json!({ "code": "refused", "message": long }));
    assert_eq!((code, message.chars().count()), (Code::Refused, MAX_MESSAGE_CHARS));
    // The code counts whatever stands beside it.
    for message in [json!(null), json!(7), json!({ "why": "none is open" })] {
        let odd = json!({ "code": "no_project", "message": message });
        assert_eq!(read(odd), (Code::NoProject, String::new()));
    }
    for error in [json!({}), json!([1]), json!(1), json!({ "code": 7 }), json!({ "code": null })] {
        assert_eq!(read(error), (Code::Other, String::new()));
    }
    // What a script's own error() leaves when nothing wraps it.
    let index = "attempt to index a nil value";
    assert_eq!(read(json!(index)), (Code::Other, index.to_owned()));
    // With a result beside it, it is still an error.
    let mut bridge = ready();
    bridge.send(&Timelines, LATER).unwrap();
    bridge.step(at(0));
    let both = br#"{"id":1,"result":{"names":[]},"error":{"code":"refused"}}"#;
    assert!(bridge.on_line(both).unwrap().unwrap().outcome.is_err());
}
