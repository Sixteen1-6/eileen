use serde_json::{Value, json};

use super::{BadArgument, IsRendering, Render, RenderStart, RenderState, RenderStatus, Rendering};
use crate::resolve::bridge::Failure;
use crate::resolve::bridge::methods::line;
use crate::resolve::bridge::methods::tests::{assert_sent, read, sent};

/// What Resolve is at: nothing, some job that it does not show, or this one.
const NOTHING: (bool, Option<&str>) = (false, None);
const SOME: (bool, Option<&str>) = (true, None);
const THIS: (bool, Option<&str>) = (true, Some("a1b2"));
const ANOTHER: (bool, Option<&str>) = (true, Some("c3d4"));

fn start(file_name: &str) -> RenderStart {
    let (preset, file_name) = ("YouTube".to_owned(), file_name.to_owned());
    RenderStart { preset, file_name, overwrite: false }
}

fn status(render_job: &str) -> RenderStatus {
    RenderStatus { render_job: render_job.to_owned() }
}

/// What the bridge says of the job `a1b2`.
fn shown(pct: impl Into<Option<f64>>, took_ms: Option<u32>, at: (bool, Option<&str>)) -> Value {
    json!({
        "render_job": "a1b2", "file": "/Users/ana/Movies/party.mov", "pct": pct.into(), "error": null,
        "took_ms": took_ms, "at": { "rendering": at.0, "render_job": at.1 },
        "status": "In corso",
    })
}

fn render(shown: Value) -> Render {
    read(&status("a1b2"), shown).unwrap()
}

#[test]
fn each_request_is_one_line_with_a_time_limit() {
    let over = RenderStart { overwrite: true, ..start("party") };
    assert_sent(&[
        (sent(&start("party")), ("render_start\tYouTube\tparty\tfalse", 30)),
        (sent(&over), ("render_start\tYouTube\tparty\ttrue", 30)),
        (sent(&status("a1b2")), ("render_status\ta1b2", 10)),
        (sent(&IsRendering), ("is_rendering", 10)),
    ]);
}

#[test]
fn a_file_name_stays_in_the_presets_folder() {
    for name in ["", ".", "..", "../party", "a/party", "..\\party", "C:party"] {
        assert_eq!(line(&start(name)), Err(BadArgument::FileName), "{name:?}");
    }
    for name in ["Jo\u{e3}o's 30th", "v1.2", ".party", "party..."] {
        assert_eq!(line(&start(name)), Ok(format!("render_start\tYouTube\t{name}\tfalse")));
    }
}

#[test]
fn a_running_render_is_known_with_or_without_its_job() {
    for (result, rendering, render_job) in [
        (json!({ "rendering": true, "render_job": "a1b2" }), true, Some("a1b2".to_owned())),
        (json!({ "rendering": true }), true, None),
        (json!({ "rendering": false, "render_job": null }), false, None),
    ] {
        assert_eq!(read(&IsRendering, result), Ok(Rendering { rendering, render_job }));
    }
}

#[test]
fn a_renders_state_goes_by_its_numbers_and_by_what_resolve_is_at() {
    let cases = [
        // While Resolve is at it, it goes on, even if it ended before the numbers were read.
        (0.0, None, THIS, RenderState::Running),
        (99.9, None, THIS, RenderState::Running),
        (100.0, None, THIS, RenderState::Running),
        (40.0, Some(1_225), THIS, RenderState::Running),
        (100.0, Some(1_225), THIS, RenderState::Running),
        // Resolve renders, and does not show what. So it may be at this one.
        (0.0, None, SOME, RenderState::Unclear),
        (99.9, None, SOME, RenderState::Unclear),
        (40.0, Some(1_225), SOME, RenderState::Unclear),
        (100.0, Some(1_225), SOME, RenderState::Complete),
        // It is at another one, or at none.
        (0.0, None, ANOTHER, RenderState::Idle),
        (99.9, None, ANOTHER, RenderState::Idle),
        (100.0, Some(1_225), ANOTHER, RenderState::Complete),
        (0.0, None, NOTHING, RenderState::Idle),
        (99.9, None, NOTHING, RenderState::Idle),
        (100.0, Some(1_225), NOTHING, RenderState::Complete),
        // A job that was shown while nothing renders is an old one.
        (100.0, Some(1_225), (false, Some("a1b2")), RenderState::Complete),
        (40.0, None, (false, Some("a1b2")), RenderState::Idle),
        (40.0, None, (false, Some("c3d4")), RenderState::Idle),
    ];
    for (pct, took_ms, at, state) in cases {
        let render = render(shown(pct, took_ms, at));
        for shows_times in [true, false] {
            assert_eq!(render.state(shows_times), state, "{render:?}");
        }
    }
}

/// Where Resolve shows times, a job has none while its file is being closed, nor once that was
/// broken off.
#[test]
fn what_a_full_render_without_a_time_means_goes_by_whether_resolve_shows_times() {
    for (at, with_times, without) in [
        (SOME, RenderState::Running, RenderState::Unclear),
        (NOTHING, RenderState::Idle, RenderState::Complete),
        (ANOTHER, RenderState::Idle, RenderState::Complete),
        ((false, Some("a1b2")), RenderState::Idle, RenderState::Complete),
    ] {
        let render = render(shown(100.0, None, at));
        assert_eq!((render.state(true), render.state(false)), (with_times, without), "{render:?}");
        assert_eq!(render.shows_times(), at.1.is_some(), "{render:?}");
    }
    assert!(render(shown(100.0, Some(1_225), NOTHING)).shows_times());
}

#[test]
fn an_error_ends_a_render_unless_resolve_is_at_it_again() {
    for (pct, at, state) in [
        (17.0, NOTHING, RenderState::Failed),
        (100.0, NOTHING, RenderState::Failed),
        (17.0, SOME, RenderState::Failed),
        (100.0, SOME, RenderState::Failed),
        (0.0, ANOTHER, RenderState::Failed),
        (17.0, THIS, RenderState::Running),
    ] {
        let mut shown = shown(pct, None, at);
        shown["error"] = json!("Disco pieno");
        assert_eq!(render(shown.clone()).state(true), state, "{shown}");
        shown["error"] = json!("");
        assert_ne!(render(shown.clone()).state(true), RenderState::Failed, "{shown}");
    }
}

/// A job that has not begun may have neither, and one of single clips no file of its own.
#[test]
fn a_job_without_a_percentage_or_a_file_has_not_begun() {
    for (at, state) in [
        (THIS, RenderState::Running),
        (SOME, RenderState::Unclear),
        (ANOTHER, RenderState::Idle),
        (NOTHING, RenderState::Idle),
    ] {
        let mut shown = shown(None, None, at);
        shown["file"] = Value::Null;
        let render = render(shown);
        assert_eq!((render.state(true), render.percent()), (state, 0), "{render:?}");
    }
}

#[test]
fn percent_is_rounded_down_and_never_out_of_range() {
    for (pct, percent) in [(-1.0, 0), (0.9, 0), (42.9, 42), (99.9, 99), (100.0, 100), (1e300, 100)]
    {
        assert_eq!(render(shown(pct, None, THIS)).percent(), percent);
    }
}

#[test]
fn a_status_is_of_the_job_that_was_asked_about() {
    let shown = shown(42.0, None, THIS);
    assert_eq!(read(&status("c3d4"), shown.clone()), Err(Failure::Unconfirmed));
    let render = render(shown);
    assert_eq!((render.job.as_str(), render.at.job()), ("a1b2", Some("a1b2")));
}

#[test]
fn a_render_counts_as_started_only_when_resolve_is_at_it_or_done() {
    let started = |shown: Value| read(&start("party"), shown).map(|render| render.state(false));
    for (shown, state) in [
        (shown(0.0, None, THIS), RenderState::Running),
        (shown(0.0, None, SOME), RenderState::Unclear),
        (shown(100.0, Some(80), NOTHING), RenderState::Complete),
        (shown(100.0, None, NOTHING), RenderState::Complete),
    ] {
        assert_eq!(started(shown), Ok(state));
    }
    let mut failed = shown(0.0, None, NOTHING);
    failed["error"] = json!("Disco pieno");
    assert_eq!(started(failed), Ok(RenderState::Failed), "the watch will say so");
    for (still_waits, why) in [(NOTHING, "never begun"), (ANOTHER, "behind another")] {
        let waits = shown(0.0, None, still_waits);
        assert_eq!(started(waits), Err(Failure::Unconfirmed), "{why}");
    }
    for job in ["", "a b", "a\u{e9}", &"x".repeat(65)] {
        let mut shown = shown(0.0, None, SOME);
        shown["render_job"] = json!(job);
        assert_eq!(started(shown), Err(Failure::Unconfirmed), "{job:?} is not the id of a job");
    }
}

#[test]
fn a_render_goes_to_the_file_that_was_asked_for() {
    for (file, as_asked) in [
        ("party.mov", true),
        ("D:\\Export\\party.mov", true),
        ("/Users/ana/party_00086400.dpx", true),
        // Resolve can put a number in front, so that no two names are the same.
        ("/Users/ana/0001_party.mov", true),
        ("/Users/ana/Timeline 1.mov", false),
        ("/Users/ana/party/Timeline 1.mov", false),
        ("D:\\party\\Timeline 1.mov", false),
        ("", false),
    ] {
        let mut shown = shown(0.0, None, THIS);
        shown["file"] = json!(file);
        assert_eq!(read(&start("party"), shown).is_ok(), as_asked, "{file:?}");
    }
    let mut unnamed = shown(0.0, None, THIS);
    unnamed["file"] = Value::Null;
    assert_eq!(read(&start("party"), unnamed), Err(Failure::Unconfirmed));
}
