//! Which app opens, for whom, and what is said of its window.

use eileen_contracts::ids::Personal;
use eileen_contracts::tools::desktop::{LaunchAppOutput, UnverifiedLaunch, WindowUnknown};

use super::leave::{callers, company};
use super::*;

/// The process that the first app is started as.
const PID: u32 = 1_001;

/// The window that a started app shows.
fn cut() -> WindowInfo {
    WindowInfo { pid: PID, ..window(3, "resolve", "Two hours") }
}

/// The desktop of [`at_work`], with some apps to open.
fn with_apps() -> Desktop {
    let desktop = at_work();
    desktop.screen.apps.set_index(vec![
        app("davinci", "DaVinci Resolve"),
        app("pro", "Adobe Premiere Pro 2026"),
        app("rush", "Adobe Premiere Rush"),
        app("com.example.siri", "Siri"),
        app("/Users/anka/Applications/Siri.app", "Siri"),
        app("calendar", "Calendar"),
        app("film", "Film \" is open"),
    ]);
    desktop
}

impl Screen {
    /// These windows are there from now on, and the first is that of the started app.
    fn opens(&self, windows: &[WindowInfo]) {
        self.show(windows);
        self.apps.set_window(PID, reference_to(&windows[0]));
    }

    /// The windows as they were, with the one of the started app before them.
    fn opens_over_the_others(&self) {
        let all = [vec![cut()], lock(&self.fake.windows).clone()].concat();
        self.opens(&all);
    }
}

impl Desktop {
    async fn launch(&self, args: Value) -> Answer {
        self.call("desktop_launch_app", args).await
    }

    /// Opens an app by its name.
    async fn open(&self, name: &str) -> Answer {
        self.launch(json!({ "name": name })).await
    }

    /// How many milliseconds have gone by since then.
    fn since(&self, then: MonoTime) -> u64 {
        (self.server.0.now().0 - then.0) / 1_000_000
    }
}

#[tokio::test(start_paused = true)]
async fn an_app_opens_by_its_name_and_the_answer_comes_with_its_window() {
    let desktop = with_apps();
    // Its app takes a while to show anything.
    desktop.screen.upon("main window", |screen, looks| {
        if looks == 20 {
            screen.opens_over_the_others();
        }
    });
    let began = desktop.server.0.now();
    let answer = desktop.open("resolve").await;
    let told = "\"DaVinci Resolve\" is open now. Its window is hwnd 3, in front.\n";
    assert_eq!(text(&answer), told);
    assert_eq!(desktop.since(began), 2_000, "ten looks in a second");
    let asked = desktop.screen.asked();
    assert_eq!(asked[..2], ["apps", "microphone"], "{asked:?}");
    assert_eq!(asked.iter().filter(|asked| **asked == "launch").count(), 1);
    assert_eq!(desktop.screen.apps.launched(), ["davinci"]);
    let window = json!({ "hwnd": 3, "pid": PID });
    assert_eq!(checked(&answer), Some(("window_in_front", &window)));
    let as_what = (answer.result.rung, answer.observed, &answer.says);
    assert_eq!(as_what, (Some(Rung::AppApi), Some(ObservedSource::Tree), &None));
    let expected = json!({
        "app": { "id": "davinci", "name": "DaVinci Resolve", "score": 800 },
        "window": window,
        "newly_opened": true,
        "previous_foreground": { "hwnd": 1, "pid": 1_001 },
        "candidates": [],
        "unverified": null,
    });
    assert_eq!(output::<Value>(answer), expected);
}

/// One that runs already has a window from the first look on, and comes forward a moment later.
#[tokio::test(start_paused = true)]
async fn an_app_that_was_open_comes_forward_and_its_window_is_no_new_one() {
    let film = || window(2, "film.exe", "Film");
    for (case, looks, is_minimized, told, took_ms) in [
        ("it comes at once", 1, false, "in front", 0),
        ("it needs a moment", 8, false, "in front", 700),
        ("its window comes back from the Dock", 8, true, "in front", 700),
        ("something keeps it behind", 100, false, "but not in front", 1_000),
        ("something keeps it away", 100, true, "minimized", 1_000),
    ] {
        let desktop = with_apps();
        desktop.screen.apps.set_window(PID, reference_to(&film()));
        if is_minimized {
            desktop.screen.minimize_by_hand(2);
        }
        desktop.screen.upon("main window", move |screen, asked| {
            if asked == looks {
                screen.alter(2, |film| film.placement.state = WindowState::Normal);
                screen.show(&[film(), window(1, "notepad.exe", "Notes")]);
            }
        });
        let began = desktop.server.0.now();
        let answer = desktop.open("resolve").await;
        let told = format!("\"DaVinci Resolve\" was open already. Its window is hwnd 2, {told}.\n");
        assert_eq!(text(&answer), told, "{case}");
        assert_eq!(desktop.since(began), took_ms, "{case}");
        let is_in_front = told.contains("in front.") && !told.contains("not");
        let kind = if is_in_front { "window_in_front" } else { "window_open" };
        assert_eq!(checked(&answer).map(|(kind, _)| kind), Some(kind), "{case}");
        let output = output::<LaunchAppOutput>(answer);
        assert_eq!(output.window, Some(reference_to(&film())), "{case}");
        assert!(!output.newly_opened, "{case}: nobody may close it again");
    }
}

/// While it starts, an app can show a window that is not its main one, or that closes again.
#[tokio::test(start_paused = true)]
async fn only_a_window_that_is_listed_ends_the_wait() {
    let desktop = with_apps();
    desktop.screen.upon("main window", |screen, looks| match looks {
        2 => screen.apps.set_window(PID, WindowRef { hwnd: 9, pid: PID }),
        5 => screen.opens_over_the_others(),
        _ => {}
    });
    let answer = desktop.open("resolve").await;
    assert!(text(&answer).ends_with("Its window is hwnd 3, in front.\n"), "{}", text(&answer));
    assert_eq!(desktop.screen.asked().iter().filter(|it| **it == "main window").count(), 6);
}

#[tokio::test(start_paused = true)]
async fn a_name_that_means_no_single_app_opens_none() {
    let ask = |said: &str, named: &str| {
        format!(
            "No single app here is called \"{said}\", so nothing was opened. It may be one of \
             these: {named}. Ask the user which one they mean.\n"
        )
    };
    let both = "\"Adobe Premiere Pro 2026\", \"Adobe Premiere Rush\"";
    // One of the two has nothing but its place, which tells the user's name.
    let twins = "\"Siri\" (com.example.siri), \"Siri\"";
    for (said, told, ids) in [
        ("premiere", ask("premiere", both), &["pro", "rush"][..]),
        ("calender", ask("calender", "\"Calendar\""), &["calendar"]),
        ("siri", ask("siri", twins), &["com.example.siri", "/Users/anka/Applications/Siri.app"]),
    ] {
        for dry_run in [false, true] {
            let desktop = with_apps();
            let answer = desktop.launch(json!({ "name": said, "dry_run": dry_run })).await;
            assert_eq!((text(&answer), checked(&answer)), (told.clone(), None));
            assert_eq!(answer.observed, Some(ObservedSource::Tree), "names are their makers'");
            let output = output::<LaunchAppOutput>(answer);
            let candidates = output.candidates.iter().map(|one| one.id.get().as_str());
            assert_eq!(candidates.collect::<Vec<_>>(), ids);
            assert_eq!((output.app, output.window, output.unverified), (None, None, None));
            assert_eq!(desktop.screen.asked(), ["apps"], "nobody looked at anything else");
        }
    }
    let desktop = with_apps();
    let why = text(&desktop.open("blen\"der\n").await);
    assert_eq!(why, "no app here is called \"blen\\\"der\": ask the user what it is called");
    // The answer can name one of two alike.
    desktop.screen.opens(&[cut()]);
    let answer = desktop.launch(json!({ "name": "com.example.siri" })).await;
    assert!(!answer.result.is_error, "{}", text(&answer));
    assert_eq!(desktop.screen.apps.launched(), ["com.example.siri"]);
}

#[tokio::test(start_paused = true)]
async fn a_dry_run_says_which_app_would_open() {
    let desktop = with_apps();
    let answer = desktop.launch(json!({ "name": "film is open", "dry_run": true })).await;
    let told = "That would open \"Film \\\" is open\". Nothing was opened yet.\n";
    assert_eq!((text(&answer), checked(&answer)), (told.to_owned(), None));
    let LaunchAppOutput { app, window, newly_opened, candidates, .. } = output(answer);
    assert_eq!(app.map(|app| (app.id.into_inner(), app.score)), Some(("film".to_owned(), 1_000)));
    assert_eq!((window, newly_opened, candidates.len()), (None, false, 1));
    assert_eq!(desktop.screen.asked(), ["apps"]);
}

/// Whatever comes of the look for its window, the app was started, and nobody is to start it again.
#[tokio::test(start_paused = true)]
async fn an_app_whose_window_is_not_known_was_started_all_the_same() {
    let refused = PlatformError::Refused { what: "the window", reason: "a setting is off" };
    let late = PlatformError::DeadlineExceeded { call: "the app" };
    let again = "One can still come, so wait for it and do not start the app again.";
    let none = |ms| format!("showed no window within {ms} ms.");
    let unread = "Which window is its own is not known: ";
    for (case, wait_ms, fails, told, reason, took_ms) in [
        ("none comes", None, None, format!("{} {again}", none(10_000)), "not_in_time", 10_000),
        ("a short wait", Some(250), None, format!("{} {again}", none(250)), "not_in_time", 300),
        ("one look", Some(0), None, format!("{} {again}", none(0)), "not_in_time", 0),
        (
            "it answers nothing",
            Some(1_000),
            Some(late),
            format!("{} {again}", none(1_000)),
            "not_in_time",
            1_000,
        ),
        (
            "the system does not allow it",
            None,
            Some(refused),
            format!(
                "{unread}the window was refused: a setting is off. Do not start the app again."
            ),
            "not_readable",
            0,
        ),
        (
            "it has ended",
            None,
            Some(PlatformError::NotFound { what: "the app" }),
            "no process of it was found after that. It may have handed over to another app, so look \
             at the windows, and do not start it again."
                .to_owned(),
            "ended",
            0,
        ),
        (
            "nobody knows why",
            Some(0),
            Some(PlatformError::Os { call: "the app", code: 5 }),
            format!(
                "{} The last look for it failed: the app failed with OS error 5. {again}",
                none(0)
            ),
            "not_in_time",
            0,
        ),
    ] {
        let desktop = with_apps();
        if let Some(error) = fails {
            desktop.screen.fail("main window", error);
        }
        let began = desktop.server.0.now();
        let args = json!({ "name": "resolve", "wait_main_window_ms": wait_ms });
        let answer = desktop.launch(args).await;
        let joined = match reason {
            "not_readable" => ".",
            "ended" => ",",
            _ => "",
        };
        let and = if joined == "." { "" } else { "and " };
        let told = format!("\"DaVinci Resolve\" was started{joined} {and}{told}\n");
        assert_eq!((text(&answer), checked(&answer)), (told, None), "{case}");
        assert_eq!(desktop.since(began), took_ms, "{case}");
        assert_eq!(answer.observed, Some(ObservedSource::Tree), "{case}");
        let expected = json!({
            "app": { "id": "davinci", "name": "DaVinci Resolve", "score": 800 },
            "window": null,
            "newly_opened": false,
            "previous_foreground": { "hwnd": 1, "pid": 1_001 },
            "candidates": [],
            "unverified": { "pid": PID, "reason": reason },
        });
        assert_eq!(output::<Value>(answer), expected, "{case}");
        assert_eq!(desktop.screen.apps.launched().len(), 1, "{case}");
    }
}

/// A look that hangs keeps a thread, so there is no other one.
#[tokio::test(start_paused = true)]
async fn a_look_that_hangs_ends_the_wait() {
    let desktop = with_apps();
    let (gate, (hangs, has_hung)) = (Arc::new(Barrier::new(2)), oneshot::channel());
    let (held, mut hangs) = (Arc::clone(&gate), Some(hangs));
    desktop.screen.upon("main window", move |_, _| {
        if let Some(hangs) = hangs.take() {
            hangs.send(()).unwrap();
            held.wait();
        }
    });
    let meanwhile = async {
        has_hung.await.unwrap();
        tokio::time::advance(LONGEST + Duration::from_millis(1)).await;
    };
    let args = json!({ "name": "resolve", "wait_main_window_ms": 60_000 });
    let (answer, ()) = tokio::join!(desktop.launch(args), meanwhile);
    gate.wait();
    let told = "\"DaVinci Resolve\" was started. Which window is its own is not known: nothing \
                answered in time. Do not start the app again.\n";
    assert_eq!(text(&answer), told);
    let unverified = UnverifiedLaunch { pid: PID, reason: WindowUnknown::NotReadable };
    assert_eq!(output::<LaunchAppOutput>(answer).unverified, Some(unverified));
}

#[tokio::test(start_paused = true)]
async fn what_does_not_open_says_why() {
    for (question, error, told) in [
        ("apps", PlatformError::Unavailable { what: "the apps" }, "the apps is not available here"),
        (
            "launch",
            PlatformError::Invalid { what: "app", detail: "it is broken".to_owned() },
            "invalid app: it is broken",
        ),
        (
            "launch",
            PlatformError::DeadlineExceeded { call: "open" },
            "the system has not said whether it opened that app: it may be asking the user about \
             it, so look at the windows, and do not ask for the app again before they have answered",
        ),
        (
            "launch",
            PlatformError::Io { what: "the opener", detail: "cut".to_owned() },
            "the opener: cut, so nobody knows what came of the change: look before you retry",
        ),
    ] {
        let desktop = with_apps();
        desktop.screen.fail(question, error);
        let why = text(&desktop.open("resolve").await);
        assert_eq!(why, told, "{question}");
        assert!(!desktop.screen.asked().contains(&"main window"));
    }
    let desktop = with_apps();
    let args = json!({ "name": "resolve", "wait_main_window_ms": 60_001 });
    let why = "a launch waits at most 60000 ms, and this one asks for 60001 ms";
    assert_eq!(text(&desktop.launch(args).await), why);
    assert_eq!(desktop.screen.asked(), [""; 0]);
}

/// An app comes up over whatever the user is at.
#[tokio::test(start_paused = true)]
async fn nobody_but_the_user_opens_an_app_while_they_are_at_something() {
    let types = "the user is at the keyboard or the mouse, so nothing gets in their way now: try \
                 again later";
    let opened = |desktop: &Desktop| desktop.screen.apps.launched().len();
    let launch = json!({ "name": "resolve" });
    for (caller, is_the_user) in callers() {
        for idle_ms in [0, 1_999, 2_000] {
            let desktop = with_apps();
            desktop.screen.upon("launch", |screen, _| screen.opens_over_the_others());
            desktop.screen.idle_ms.store(idle_ms, Ordering::SeqCst);
            let answer =
                desktop.call_as(caller.clone(), "desktop_launch_app", launch.clone()).await;
            let is_refused = !is_the_user && idle_ms < 2_000;
            let case = format!("{caller:?} after {idle_ms} ms: {}", text(&answer));
            assert_eq!(text(&answer) == types, is_refused, "{case}");
            assert_eq!(
                (answer.result.is_error, opened(&desktop)),
                (is_refused, usize::from(!is_refused)),
                "{case}"
            );
        }
    }
    for (case, why, happens) in company() {
        for (caller, is_refused) in [(CallOrigin::Core, false), (CallOrigin::Session, true)] {
            let desktop = with_apps();
            happens(&desktop.screen);
            let answer = desktop.call_as(caller, "desktop_launch_app", launch.clone()).await;
            let why = why.filter(|_| is_refused);
            assert_eq!(answer.result.is_error, why.is_some(), "{case}: {}", text(&answer));
            assert!(why.is_none_or(|why| text(&answer).starts_with(why)), "{case}");
            assert_eq!(opened(&desktop), usize::from(why.is_none()), "{case}");
        }
    }
    // The user has begun to type by the last look.
    let desktop = with_apps();
    desktop.screen.upon("windows", |screen, _| screen.idle_ms.store(0, Ordering::SeqCst));
    assert_eq!((text(&desktop.open("resolve").await).as_str(), opened(&desktop)), (types, 0));
}

/// What the user types into it would go into the app.
#[tokio::test(start_paused = true)]
async fn no_app_opens_over_a_question_for_the_users_password() {
    let asks = window(3, "CredentialUIBroker.exe", "Your password");
    let notes = window(1, "notepad.exe", "Notes");
    for (caller, _) in callers() {
        // The user can turn to something else while it asks.
        for windows in [[asks.clone(), notes.clone()], [notes.clone(), asks.clone()]] {
            let desktop = with_apps();
            desktop.screen.show(&windows);
            let launch = json!({ "name": "resolve" });
            let answer = desktop.call_as(caller.clone(), "desktop_launch_app", launch).await;
            let told = text(&answer);
            assert!(told.starts_with("the system is asking the user for their finger"), "{told}");
            assert_eq!(desktop.screen.apps.launched(), [""; 0]);
        }
    }
}

/// So it is on a Mac whose user has not given the permission for that. Nobody else opens anything
/// then, because what the user is at cannot be seen.
#[tokio::test(start_paused = true)]
async fn what_the_user_asks_for_opens_also_where_nobody_may_look_at_windows() {
    let refused = |desktop: &Desktop, question| {
        let error = PlatformError::Refused { what: "reading windows", reason: "a setting is off" };
        desktop.screen.fail(question, error);
    };
    let launch = json!({ "name": "resolve" });
    let why = "reading windows was refused: a setting is off";
    for (caller, is_the_user) in callers() {
        let desktop = with_apps();
        refused(&desktop, "windows");
        refused(&desktop, "main window");
        let answer = desktop.call_as(caller, "desktop_launch_app", launch.clone()).await;
        let opened = desktop.screen.apps.launched().len();
        assert_eq!((opened, answer.result.is_error), (is_the_user.into(), !is_the_user));
        // They need not wait until the system has said whether they are in a call.
        assert_eq!(desktop.screen.asked().contains(&"microphone"), !is_the_user);
        if is_the_user {
            let told = format!(
                "\"DaVinci Resolve\" was started. Which window is its own is not known: {why}. Do \
                 not start the app again.\n"
            );
            assert_eq!(text(&answer), told);
        } else {
            assert_eq!(text(&answer), why);
        }
    }
    // They allow it while the app opens. Nobody closes a window that may have been there before.
    let desktop = with_apps();
    refused(&desktop, "windows");
    desktop.screen.upon("launch", |screen, _| {
        lock(&screen.fails).clear();
        screen.opens_over_the_others();
    });
    let answer = desktop.call_as(CallOrigin::Core, "desktop_launch_app", launch.clone()).await;
    let output = output::<LaunchAppOutput>(answer);
    assert_eq!(output.window, Some(reference_to(&cut())));
    assert_eq!((output.newly_opened, output.previous_foreground), (false, None));
    // Whatever else is wrong can hide a question for their password.
    let desktop = with_apps();
    desktop.screen.fail("windows", PlatformError::Unavailable { what: "the list" });
    let answer = desktop.call_as(CallOrigin::Core, "desktop_launch_app", launch).await;
    assert_eq!(text(&answer), "the list is not available here");
    assert_eq!(desktop.screen.apps.launched(), [""; 0]);
}

/// Two versions of an app share its identifier, which means the first of them.
#[tokio::test(start_paused = true)]
async fn a_candidate_that_is_asked_for_opens_and_no_other_version_of_it() {
    let desktop = with_apps();
    let version = |year: &str| AppEntry {
        path: Some(Personal::new(format!("/Applications/Photo {year}.app"))),
        ..app("com.example.photo", &format!("Photo Maker {year}"))
    };
    let other = AppEntry { path: None, ..app("viewer", "Photo Maker 2025 Viewer") };
    desktop.screen.apps.set_index(vec![version("2026"), version("2025"), other]);
    let ids = ["com.example.photo", "/Applications/Photo 2025.app", "viewer"];
    for (said, first) in [("photo maker", ids[0]), ("maker 2025", ids[1])] {
        let find = json!({ "name": said, "dry_run": true });
        let found = output::<LaunchAppOutput>(desktop.launch(find).await);
        let found: Vec<_> = found.candidates.into_iter().map(|one| one.id.into_inner()).collect();
        assert_eq!(found, [first, ids[2]], "{said}");
    }
    let names = ["Photo Maker 2026", "Photo Maker 2025", "Photo Maker 2025 Viewer"];
    for (id, name) in ids.into_iter().zip(names) {
        let told = text(&desktop.launch(json!({ "name": id, "dry_run": true })).await);
        assert_eq!(told, format!("That would open \"{name}\". Nothing was opened yet.\n"));
    }
}

/// Mail is written by others, and nothing is told of a private window but where it is.
#[tokio::test(start_paused = true)]
async fn an_answer_counts_as_having_seen_the_window_that_it_names() {
    for (process, observed) in [
        ("resolve", ObservedSource::Tree),
        ("OUTLOOK.EXE", ObservedSource::Web),
        ("Signal.exe", ObservedSource::Tree),
    ] {
        let desktop = with_apps();
        desktop.screen.opens(&[WindowInfo { process: process.to_owned(), ..cut() }]);
        let answer = desktop.open("resolve").await;
        assert_eq!(answer.observed, Some(observed), "{process}");
        assert!(!whole(&answer).contains("Two hours"), "{}", whole(&answer));
    }
}

/// The user says stop while the system is still asked for the windows, or for the app.
#[tokio::test(start_paused = true)]
async fn no_app_opens_once_nobody_waits() {
    for (question, opened) in [("apps", 0), ("windows", 0), ("launch", 1)] {
        let desktop = with_apps();
        let (gate, (hangs, has_hung)) = (Arc::new(Barrier::new(2)), oneshot::channel());
        let (held, mut hangs) = (Arc::clone(&gate), Some(hangs));
        desktop.screen.upon(question, move |_, _| {
            if let Some(hangs) = hangs.take() {
                hangs.send(()).unwrap();
                held.wait();
            }
        });
        tokio::select! {
            biased;
            hung = has_hung => hung.unwrap(),
            answer = desktop.open("resolve") => panic!("it hangs: {}", text(&answer)),
        }
        gate.wait();
        while Arc::strong_count(&desktop.server.0) > 1 {
            std::thread::yield_now();
        }
        assert_eq!(desktop.screen.apps.launched().len(), opened, "{question}");
        assert!(!desktop.screen.asked().contains(&"main window"), "{question}");
    }
}
