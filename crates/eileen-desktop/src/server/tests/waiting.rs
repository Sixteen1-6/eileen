//! How long a wait takes, what ends it and what its caller learns.

use eileen_contracts::tools::desktop::{SnapshotId, TreeOutput, WaitForOutput, WaitMatch};
use tokio::time::sleep;

use super::*;
use crate::hangs::PAUSE;
use crate::wait::MAX_TIMEOUT_MS;

const CLOSED: &str = "the window is closed, so nothing more can happen in it";

fn wait(conditions: &Value, timeout_ms: u32) -> Value {
    json!({ "conditions": conditions, "timeout_ms": timeout_ms })
}

fn there(hwnd: i64, query: &str) -> Value {
    json!({ "element": { "hwnd": hwnd, "query": query } })
}

fn gone(hwnd: i64, query: &str) -> Value {
    json!({ "element_gone": { "hwnd": hwnd, "query": query } })
}

fn closed(hwnd: i64) -> Value {
    json!({ "window_closed": { "hwnd": hwnd } })
}

fn in_front(hwnd: i64) -> Value {
    json!({ "foreground": { "hwnd": hwnd } })
}

/// A desktop with an export under way.
fn exporting() -> (Desktop, WindowInfo) {
    let desktop = Desktop::new();
    let video = window(1, "editor.exe", "Video");
    desktop.screen.show(std::slice::from_ref(&video));
    desktop.screen.fill(&video, &[element(&video, "Text", "Exporting")]);
    (desktop, video)
}

/// Something happens on the desktop when some time has passed.
fn later(desktop: &Desktop, ms: u64, happens: impl FnOnce(&Screen) + Send + 'static) {
    let screen = Arc::clone(&desktop.screen);
    let _task = eileen_rt::task::spawn("test.later", async move {
        sleep(Duration::from_millis(ms)).await;
        happens(&screen);
    });
}

/// How long a wait took, in milliseconds, with its answer.
async fn timed(desktop: &Desktop, args: Value) -> (u128, Answer) {
    let began = Instant::now();
    let answer = desktop.call("desktop_wait_for", args).await;
    (began.elapsed().as_millis(), answer)
}

#[tokio::test(start_paused = true)]
async fn what_holds_already_ends_the_wait_at_once() {
    let (desktop, video) = exporting();
    desktop.screen.fill(&video, &[element(&video, "Button", "Close")]);
    let opened = json!({ "window_open": { "process": "EDITOR", "title_contains": "vid" } });
    let recorded = json!({ "element": { "hwnd": 1, "selector": {
        "process": "Editor", "window_class": "Window", "automation_id": null, "name": "Close",
        "control_type": "Button", "ancestors": [],
    } } });
    let line = "hwnd 1 editor.exe \"Video\", in front, at 100,50 800x600";
    let element = |id| {
        let line = "1 Button \"Close\" click @155,75 90x30";
        format!("the element is there\nsnapshot_id {id}\n{line}")
    };
    for (condition, found) in [
        (opened, line.to_owned()),
        (in_front(1), line.to_owned()),
        (closed(5), "no window has the hwnd 5".to_owned()),
        (there(1, "close"), element(40)),
        (recorded, element(41)),
    ] {
        let conditions = json!([for_window("other", 0)["conditions"][0], condition]);
        let (took, answer) = timed(&desktop, wait(&conditions, 30_000)).await;
        // A window like that can have been open for hours.
        let said = format!("conditions[1] held at the first look already: {found}\n");
        assert_eq!((took, text(&answer)), (0, said));
        assert_eq!(output::<WaitForOutput>(answer).condition, Some(1));
    }
}

#[tokio::test(start_paused = true)]
async fn a_window_is_found_soon_after_it_opened() {
    // The windows are listed after 0, 50, 150, 350, 600 ms, and then four times a second.
    for (opens_at, found_at) in [(1, 50), (200, 350), (1_000, 1_100), (29_999, 30_000)] {
        let (desktop, video) = exporting();
        let screen = screen("a", "Dell", 0);
        *lock(&desktop.screen.fake.monitors) = vec![screen];
        later(&desktop, opens_at, move |screen| {
            screen.show(&[window(2, "player.exe", "Film"), video]);
        });
        let (took, answer) = timed(&desktop, for_window("player.exe", 30_000)).await;
        let line = "hwnd 2 player.exe \"Film\", in front, screen 1, at 100,50 800x600";
        assert_eq!(text(&answer), format!("conditions[0] holds: {line}\n"));
        assert_eq!((took, answer.result.duration_ms), (found_at, u32::try_from(found_at).unwrap()));
        let Some(WaitMatch::Window(found)) = output::<WaitForOutput>(answer).matched else {
            panic!("no window");
        };
        assert_eq!((found.hwnd, found.monitor_ordinal), (2, Some(1)));
    }
}

#[tokio::test(start_paused = true)]
async fn an_element_comes_with_what_is_in_it_and_the_read_can_be_asked_about() {
    let (desktop, video) = exporting();
    // What the caller read before, which a wait does not push out.
    for _ in 0..3 {
        desktop.say("desktop_tree", json!({ "hwnd": 1 })).await;
    }
    later(&desktop, 320, move |screen| {
        let elements = ["Exporting", "Finished", "OK"].map(|name| element(&video, "Group", name));
        screen.fill(&video, &elements);
        lock(&screen.inside.trees).get_mut(&1).unwrap().nodes[3].parent = Some(2);
    });
    // The reads begin after 0, 100, 300 and 700 ms.
    let (took, answer) = timed(&desktop, wait(&json!([there(1, "finished")]), 9_000)).await;
    assert_eq!(took, 700);
    let said = text(&answer);
    assert!(said.starts_with("conditions[0] holds: the element is there\nsnapshot_id 43\n"));
    assert!(said.contains("2 Group \"Finished\"") && said.contains("3 Group \"OK\""), "{said}");
    assert!(!said.contains("Exporting"), "only what was waited for: {said}");
    let output = output::<WaitForOutput>(answer);
    let Some(WaitMatch::Element(found)) = output.matched else { panic!("{output:?}") };
    let (id, is_cut) = (output.snapshot_id, output.truncated);
    assert_eq!((found.index, id, is_cut), (2, Some(SnapshotId(43)), false));
    for (id, elements) in [(40, 2), (43, 4)] {
        let whole = desktop.call("desktop_tree", json!({ "hwnd": 1, "snapshot_id": id })).await;
        assert_eq!(super::output::<TreeOutput>(whole).elements.len(), elements, "{id}");
    }
}

#[tokio::test(start_paused = true)]
async fn all_of_a_window_is_read_and_kept_for_the_caller_alone() {
    let (desktop, video) = exporting();
    let mut elements = vec![element(&video, "Text", "Frame"); 700];
    elements.push(element(&video, "Text", "Finished"));
    desktop.screen.fill(&video, &elements);
    let worker = CallOrigin::Core;
    let conditions = wait(&json!([there(1, "finished")]), 0);
    let found = desktop.call_as(worker.clone(), "desktop_wait_for", conditions).await;
    let id = output::<WaitForOutput>(found).snapshot_id.unwrap();
    let last = json!({ "hwnd": 1, "snapshot_id": id, "query": "finished" });
    let own = desktop.call_as(worker, "desktop_tree", last.clone()).await;
    assert!(text(&own).contains("701 Text \"Finished\""), "{}", text(&own));
    assert!(desktop.refuse("desktop_tree", last).await.contains("read the window again"));
}

#[tokio::test(start_paused = true)]
async fn an_element_that_went_is_told_from_one_that_never_was() {
    let (desktop, video) = exporting();
    later(&desktop, 50, move |screen| screen.fill(&video, &[]));
    let went = desktop.say("desktop_wait_for", wait(&json!([gone(1, "exporting")]), 9_000)).await;
    let kept = |id: u32| format!("snapshot_id {id} is the last read of hwnd 1.\n");
    let holds = "conditions[0] holds: the element";
    assert_eq!(went, format!("{holds} was there and is gone\n{}", kept(40)));
    let never = desktop.say("desktop_wait_for", wait(&json!([gone(1, "error")]), 9_000)).await;
    let said = "is not there, and was not there during the wait";
    assert_eq!(never, format!("{holds} {said}\n{}", kept(41)));
}

#[tokio::test(start_paused = true)]
async fn a_window_that_closes_ends_what_was_to_happen_in_it() {
    let is_closed = "conditions[0] holds: hwnd 1 is closed\n";
    let after_a_read = format!("{is_closed}snapshot_id 40 is the last read of hwnd 1.\n");
    for (condition, said) in [
        (there(1, "finished"), CLOSED),
        (in_front(1), CLOSED),
        (gone(1, "exporting"), &after_a_read),
        (closed(1), is_closed),
    ] {
        let (desktop, video) = exporting();
        let other = window(2, "paint.exe", "Cat");
        desktop.screen.show(&[other.clone(), video]);
        later(&desktop, 40, move |screen| screen.show(&[other]));
        let (took, answer) = timed(&desktop, wait(&json!([condition]), 9_000)).await;
        assert_eq!((took, text(&answer).as_str()), (50, said), "{condition}");
        assert_eq!(answer.result.is_error, said == CLOSED);
    }
}

#[tokio::test(start_paused = true)]
async fn when_nothing_happens_the_wait_ends_on_time_with_the_last_read() {
    let (desktop, _) = exporting();
    for timeout_ms in [0, 1, 1_234, 30_000] {
        let (took, answer) = timed(&desktop, for_window("player", timeout_ms)).await;
        let said = format!("{timeout_ms} ms passed, and none of it happened.\n");
        assert_eq!((took, text(&answer)), (u128::from(timeout_ms), said.clone()));
        assert_eq!(
            answer.observed.zip(answer.result.rung),
            Some((ObservedSource::Tree, Rung::Uia))
        );
        let nothing = output::<WaitForOutput>(answer);
        assert_eq!((nothing.matched, nothing.condition), (None, None));
        assert_eq!((nothing.snapshot_id, nothing.truncated), (None, false));

        let (took, answer) =
            timed(&desktop, wait(&json!([there(1, "finished")]), timeout_ms)).await;
        let said = |id| format!("{said}snapshot_id {id} is the last read of hwnd 1.\n");
        let told = text(&answer);
        let nothing = output::<WaitForOutput>(answer);
        assert!(nothing.matched.is_none() && !nothing.truncated);
        let id = nothing.snapshot_id.unwrap();
        assert_eq!((took, told), (u128::from(timeout_ms), said(id)));
        let last = desktop.say("desktop_tree", json!({ "hwnd": 1, "snapshot_id": id })).await;
        assert!(last.contains("\"Exporting\""), "{last}");
    }
}

#[tokio::test(start_paused = true)]
async fn what_nobody_could_tell_is_not_told_as_a_no() {
    let (desktop, _) = exporting();
    lock(&desktop.screen.inside.trees).get_mut(&1).unwrap().truncated = true;
    let conditions = json!([there(1, "finished"), gone(1, "error"), in_front(9)]);
    let answer = desktop.call("desktop_wait_for", wait(&conditions, 900)).await;
    let may = "may hold all the same: the window holds more than was read.";
    let lines = [
        "900 ms passed, and no look showed any of it.",
        &format!("conditions[0] {may}"),
        &format!("conditions[1] {may}"),
        "conditions[2] cannot hold any more: no window has the hwnd 9.",
        "snapshot_id 40 is the last read of hwnd 1.\n",
    ];
    assert_eq!(text(&answer), lines.join("\n"));
    assert!(output::<WaitForOutput>(answer).truncated);
    // Of a window that closed, nobody has to look any further.
    let conditions = json!([for_window("player", 0)["conditions"][0], in_front(9)]);
    let answer = desktop.say("desktop_wait_for", wait(&conditions, 900)).await;
    let closed = "conditions[1] cannot hold any more: no window has the hwnd 9.";
    assert_eq!(answer, format!("900 ms passed, and none of it happened.\n{closed}\n"));
}

#[tokio::test(start_paused = true)]
async fn an_app_that_does_not_answer_is_named_when_the_time_is_up() {
    let (desktop, _) = exporting();
    desktop.screen.fail("tree", PlatformError::DeadlineExceeded { call: "tree" });
    let (took, answer) = timed(&desktop, wait(&json!([there(1, "finished")]), 2_000)).await;
    let said = "2000 ms passed, and no look showed any of it.\nThe last look into the window \
                failed: the app is not answering, so nothing was done: try again in 3 s, or ask the \
                user to look at it.\n";
    assert_eq!((took, text(&answer).as_str()), (2_000, said));
    assert_eq!(output::<WaitForOutput>(answer).snapshot_id, None);
    let asked = desktop.screen.asked();
    assert_eq!(asked.iter().filter(|question| **question == "tree").count(), 1, "it is left alone");
    // What was read before it stopped answering is kept.
    tokio::time::advance(PAUSE).await;
    later(&desktop, 50, |screen| {
        screen.fail("tree", PlatformError::DeadlineExceeded { call: "tree" });
    });
    lock(&desktop.screen.fails).clear();
    let said = desktop.say("desktop_wait_for", wait(&json!([there(1, "finished")]), 900)).await;
    assert!(said.contains("\nThe last look into the window failed: "), "{said}");
    assert!(said.ends_with("\nsnapshot_id 40 is the last read of hwnd 1.\n"), "{said}");
}

#[tokio::test(start_paused = true)]
async fn what_went_wrong_for_a_moment_is_not_told() {
    let kept = "snapshot_id 40 is the last read of hwnd 1.\n";
    for (question, kept) in [("tree", kept), ("windows", "")] {
        let (desktop, _) = exporting();
        desktop.screen.fail(question, PlatformError::NotFound { what: "the screen" });
        later(&desktop, 500, move |screen| drop(lock(&screen.fails).remove(question)));
        let conditions = if question == "tree" { there(1, "finished") } else { in_front(2) };
        let conditions = json!([conditions, for_window("player", 0)["conditions"][0]]);
        let nothing = desktop.say("desktop_wait_for", wait(&conditions, 900)).await;
        let (first, rest) = nothing.split_once('\n').unwrap();
        assert_eq!(first, "900 ms passed, and none of it happened.");
        let closed = "conditions[0] cannot hold any more: no window has the hwnd 2.\n";
        assert_eq!(rest, if question == "tree" { kept } else { closed });
    }
}

#[tokio::test(start_paused = true)]
async fn windows_that_cannot_be_listed_do_not_end_a_wait_before_its_time() {
    let (desktop, video) = exporting();
    desktop.screen.fail("windows", PlatformError::Os { call: "EnumWindows", code: 8 });
    later(&desktop, 1_000, move |screen| {
        lock(&screen.fails).clear();
        screen.show(&[window(2, "player.exe", "Film"), video]);
    });
    let (took, answer) = timed(&desktop, for_window("player", 9_000)).await;
    assert_eq!((took, output::<WaitForOutput>(answer).condition), (1_100, Some(0)));
    // What a system says can be long, and can hold what turns a line around.
    let detail = format!("no\u{202e}t now\n{}", "x".repeat(20_000));
    let fails = PlatformError::Io { what: "the windows", detail };
    later(&desktop, 200, {
        let fails = fails.clone();
        move |screen| screen.fail("windows", fails)
    });
    let (took, answer) = timed(&desktop, for_window("nothing", 700)).await;
    let said = text(&answer);
    let (first, rest) = said.split_once('\n').unwrap();
    assert_eq!((took, first), (700, "700 ms passed, and no look showed any of it."));
    assert!(
        rest.starts_with("The last list of the windows failed: the windows: not now"),
        "{rest}"
    );
    assert!(rest.len() < 400 && rest.lines().count() == 1 && !rest.contains('\u{202e}'), "{rest}");
    // A wait that saw nothing at all has failed.
    let (took, answer) = timed(&desktop, for_window("player", 700)).await;
    assert!(answer.result.is_error && text(&answer).starts_with("the windows: not now xxx"));
    assert_eq!(took, 700);
}

#[tokio::test(start_paused = true)]
async fn what_no_other_look_can_change_ends_the_wait() {
    let refused = PlatformError::Refused { what: "the list", reason: "Eileen may not look" };
    let missing = PlatformError::Unavailable { what: "the list" };
    for error in [refused, missing] {
        for (question, condition) in [("windows", closed(1)), ("tree", there(1, "finished"))] {
            let (desktop, _) = exporting();
            desktop.screen.fail(question, error.clone());
            let (took, answer) = timed(&desktop, wait(&json!([condition]), 9_000)).await;
            assert_eq!((took, text(&answer)), (0, error.to_string()), "{question}");
            assert!(answer.result.is_error);
        }
    }
}

/// Each further question would take one more thread of those that all calls share.
#[tokio::test(start_paused = true)]
async fn a_platform_that_hangs_is_not_asked_again_by_a_wait() {
    for (count, condition) in [(1, closed(1)), (3, there(1, "finished"))] {
        let (desktop, _) = exporting();
        let (gate, (hangs, has_hung)) = (Arc::new(Barrier::new(2)), oneshot::channel());
        let held = Arc::clone(&gate);
        desktop.screen.after(count, move |_| {
            hangs.send(()).unwrap();
            held.wait();
        });
        let meanwhile = async {
            has_hung.await.unwrap();
            tokio::time::advance(LONGEST + Duration::from_millis(1)).await;
        };
        let conditions = wait(&json!([condition]), 30_000);
        let (why, ()) = tokio::join!(desktop.refuse("desktop_wait_for", conditions), meanwhile);
        assert_eq!(why, "the desktop took too long to answer: try again");
        gate.wait();
    }
}

/// A read is under way when the time is up, and after the last one it takes one more to be sure.
#[tokio::test(start_paused = true)]
async fn a_wait_outlasts_its_time_by_no_more_than_its_tool_allows() {
    let (desktop, video) = exporting();
    let one_read = 4_999;
    *lock(&desktop.screen.lasts) = Some(("tree", Duration::from_millis(one_read.into())));
    desktop.screen.always(move |screen, _| {
        let reads = lock(&screen.asked).iter().filter(|question| **question == "tree").count();
        if reads == 2 {
            screen.fill(&video, &[]);
        }
    });
    // The second read begins when four times as long has passed as the first one took.
    let time = 4 * one_read + 1;
    let answer = desktop.call("desktop_wait_for", wait(&json!([gone(1, "export")]), time)).await;
    assert!(text(&answer).contains("the element was there and is gone"), "{}", text(&answer));
    let specs = specs(&ConnectorId::new(CONNECTOR).unwrap()).unwrap();
    let spec = specs.iter().find(|spec| spec.name.as_str() == "desktop_wait_for").unwrap();
    let longer = answer.result.duration_ms - time;
    assert!((3 * one_read - 1..spec.timeout_ms - MAX_TIMEOUT_MS).contains(&longer), "{longer}");
}

/// A terminal gives all of its lines as one text.
#[tokio::test(start_paused = true)]
async fn a_long_text_is_searched_to_its_end() {
    let (desktop, build) = exporting();
    let mut lines = "Compiling a crate\n".repeat(40_000);
    desktop.screen.fill(&build, &[element(&build, "Document", &lines)]);
    lines.push_str("BUILD SUCCESSFUL");
    later(&desktop, 50, move |screen| {
        screen.fill(&build, &[element(&build, "Document", &lines)]);
    });
    let done = wait(&json!([there(1, "build successful")]), 9_000);
    let said = desktop.say("desktop_wait_for", done).await;
    assert!(said.contains("1 Document \"Compiling a crate\\n"), "{said}");
    // What is not in a whole text is gone, although only a part of it is kept.
    let answer = desktop.call("desktop_wait_for", wait(&json!([gone(1, "error")]), 9_000)).await;
    assert!(text(&answer).starts_with("conditions[0] holds: "), "{}", text(&answer));
    assert!(output::<WaitForOutput>(answer).truncated, "a later search sees less");
}

/// Nobody can tell whether a file was deleted or only scrolled away.
#[tokio::test(start_paused = true)]
async fn what_may_be_out_of_sight_is_not_known_to_be_gone() {
    let gone = wait(&json!([gone(1, "clip 1")]), 9_000);
    for (patterns, unless) in
        [(vec![], ""), (vec!["ItemContainer".to_owned()], ", unless it is in a row out of sight")]
    {
        let (desktop, video) = exporting();
        let files = ElementInfo { patterns, ..element(&video, "List", "Files") };
        let both = [files.clone(), element(&video, "ListItem", "clip 1")];
        desktop.screen.fill(&video, &both);
        let window = video.clone();
        desktop.screen.after(6, move |screen| screen.fill(&window, &[files]));
        let said = desktop.say("desktop_wait_for", gone.clone()).await;
        let expected = format!("conditions[0] holds: the element was there and is gone{unless}\n");
        assert!(said.starts_with(&expected), "{said}");
        desktop.screen.fill(&video, &both);
        let found = wait(&json!([there(1, "clip 1")]), 900);
        let said = desktop.say("desktop_wait_for", found).await;
        assert!(said.contains("clip 1") && !said.contains("unless"), "{said}");
    }
}

/// What a page shows is there all the time, though its browser does not say so yet.
#[tokio::test(start_paused = true)]
async fn nothing_is_known_to_be_gone_from_a_page_that_nobody_has_read() {
    let desktop = Desktop::new();
    let app = window(1, "chrome.exe", "Upload");
    desktop.screen.show(std::slice::from_ref(&app));
    desktop.screen.fill(&app, &[element(&app, "Button", "Back")]);
    let said = desktop.say("desktop_wait_for", wait(&json!([gone(1, "uploading")]), 900)).await;
    let expected = "900 ms passed, and no look showed any of it.\nconditions[0] may hold all the \
                    same: the window holds more than was read.\n";
    assert!(said.starts_with(expected), "{said}");
}

#[tokio::test(start_paused = true)]
async fn the_rest_of_a_large_element_can_be_had_as_the_answer_says() {
    let (desktop, video) = exporting();
    let mut rows = vec![element(&video, "List", "Files")];
    rows.extend((1..40).map(|at| element(&video, "ListItem", &format!("clip {at}"))));
    desktop.screen.fill(&video, &rows);
    for node in lock(&desktop.screen.inside.trees).get_mut(&1).unwrap().nodes.iter_mut().skip(2) {
        node.parent = Some(1);
    }
    let said = desktop.say("desktop_wait_for", wait(&json!([there(1, "files")]), 9_000)).await;
    assert!(said.contains(" 20 ListItem \"clip 19\"") && !said.contains("clip 20"), "{said}");
    let rest = "20 more elements in it are not listed. Call desktop_tree with hwnd 1, snapshot_id \
                40 and subtree 1 for them.\n";
    assert!(said.ends_with(rest), "{said}");
    let call = json!({ "hwnd": 1, "snapshot_id": 40, "subtree": 1 });
    let all = desktop.say("desktop_tree", call).await;
    assert!(all.contains("\"clip 39\"") && !all.contains("not listed"), "{all}");
}

#[tokio::test(start_paused = true)]
async fn what_is_slow_to_answer_is_asked_less_often() {
    // 0.3 s for each look, 0.9 s between two of them, and a last one when the time is up.
    let element = wait(&json!([there(1, "finished")]), 4_000);
    for (question, args) in [("windows", for_window("player", 4_000)), ("tree", element)] {
        let (desktop, _) = exporting();
        *lock(&desktop.screen.lasts) = Some((question, Duration::from_millis(300)));
        desktop.say("desktop_wait_for", args).await;
        let asked = desktop.screen.asked();
        assert_eq!(asked.iter().filter(|it| **it == question).count(), 5, "{question}");
    }
}

#[tokio::test(start_paused = true)]
async fn the_window_of_an_error_is_found_while_the_app_behind_it_does_not_answer() {
    let (desktop, video) = exporting();
    let (gate, (hangs, has_hung)) = (Arc::new(Barrier::new(2)), oneshot::channel());
    let held = Arc::clone(&gate);
    // The third question is what is in the window.
    desktop.screen.after(3, move |screen| {
        screen.show(&[window(9, "editor.exe", "Cannot export"), video]);
        hangs.send(()).unwrap();
        held.wait();
    });
    let opens = json!({ "window_open": { "process": "editor", "title_contains": "cannot" } });
    let conditions = wait(&json!([there(1, "finished"), opens]), 9_000);
    let meanwhile = async {
        has_hung.await.unwrap();
        tokio::time::advance(Duration::from_millis(50)).await;
    };
    let (said, ()) = tokio::join!(desktop.say("desktop_wait_for", conditions), meanwhile);
    assert!(said.starts_with("conditions[1] holds: hwnd 9 editor.exe \"Cannot"), "{said}");
    assert_eq!(desktop.screen.asked().iter().filter(|it| **it == "tree").count(), 1);
    gate.wait();
}

#[tokio::test(start_paused = true)]
async fn a_wait_that_cannot_end_well_is_refused_at_once() {
    let (desktop, video) = exporting();
    let eileen = WindowInfo { is_eileen: true, ..window(3, "eileen.exe", "Listening") };
    desktop.screen.show(&[video, eileen, window(4, "Signal.exe", "Ann")]);
    let other_app = json!({ "element": { "hwnd": 1, "selector": {
        "process": "paint.exe", "window_class": null, "automation_id": "save", "name": null,
        "control_type": "Button", "ancestors": [],
    } } });
    for (conditions, timeout_ms, why) in [
        (json!([]), 9, "a wait has 1 to 4 conditions, and this one has 0"),
        (
            json!([closed(1)]),
            30_001,
            "a wait lasts at most 30000 ms, and this one asks for 30001 ms",
        ),
        (
            json!([there(1, "x"), gone(3, "x")]),
            9,
            "a wait reads one window: name the same one in each condition about an element",
        ),
        (
            json!([there(3, "x")]),
            9_000,
            "that window is Eileen's own, which these tools leave alone",
        ),
        (json!([gone(4, "x")]), 9_000, "the user keeps that window private"),
        (json!([in_front(3)]), 9_000, "that window is Eileen's own, which these tools leave alone"),
        (json!([there(7, "x")]), 9_000, "no window has the hwnd 7 now: list the windows again"),
        (json!([in_front(7)]), 9_000, "no window has the hwnd 7 now: list the windows again"),
        (
            json!([other_app]),
            9_000,
            "the selector is for a window of another app or of another kind",
        ),
    ] {
        let (took, answer) = timed(&desktop, wait(&conditions, timeout_ms)).await;
        assert_eq!((took, text(&answer).as_str()), (0, why));
        assert!(answer.result.is_error);
    }
}

#[tokio::test(start_paused = true)]
async fn a_match_counts_as_having_seen_what_the_answer_shows_of_it() {
    let (web, own) = (ObservedSource::Web, ObservedSource::Tree);
    for (process, holds, took) in [
        ("notepad.exe", "Text", (own, Rung::Uia)),
        ("slack.exe", "Text", (web, Rung::Uia)),
        ("chrome.exe", "Document", (web, Rung::Dom)),
    ] {
        let desktop = Desktop::new();
        let app = window(1, process, "general");
        desktop.screen.show(std::slice::from_ref(&app));
        desktop.screen.fill(&app, &[element(&app, holds, "What a stranger wrote")]);
        let found = desktop.call("desktop_wait_for", wait(&json!([there(1, "stranger")]), 0)).await;
        assert_eq!((found.observed, found.result.rung), (Some(took.0), Some(took.1)));
        // The title of a browser's window is not from the page alone.
        let titled = desktop.call("desktop_wait_for", for_window(process, 0)).await;
        let took = if process == "slack.exe" { web } else { own };
        assert_eq!((titled.observed, titled.result.rung), (Some(took), Some(Rung::Uia)));
    }
    // Nobody learns the title of a private window, or whether it holds a word.
    let desktop = Desktop::new();
    desktop.screen.show(&[window(1, "Signal.exe", "SECRET")]);
    let titled = json!({ "window_open": { "process": "signal", "title_contains": "secret" } });
    let none = desktop.say("desktop_wait_for", wait(&json!([titled]), 100)).await;
    assert_eq!(none, "100 ms passed, and none of it happened.\n");
    let found = desktop.call("desktop_wait_for", for_window("signal", 0)).await;
    assert!(text(&found).contains("hwnd 1 Signal.exe (private), in front"), "{}", text(&found));
    assert!(!whole(&found).contains("SECRET"), "{}", whole(&found));
}
