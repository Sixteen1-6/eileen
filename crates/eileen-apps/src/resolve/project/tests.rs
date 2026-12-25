use proptest::prelude::*;

use super::{
    Code, Failure, MAX_NAME_CHARS, MAX_OFFERED, MAX_QUESTION_CHARS, NO_PROJECT, NO_TIMELINE,
    NOT_OPENED, NOT_SWITCHED, Names, NextStep, Offer, ProjectView, TimelineSearch,
};

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| (*name).to_owned()).collect()
}

/// The Project Manager with these projects in it, as Resolve starts.
fn manager(recent: &[&str]) -> ProjectView {
    ProjectView { recent: names(recent), ..ProjectView::default() }
}

/// An open project with these timelines, none of them current.
fn open(project: &str, timelines: &[&str]) -> ProjectView {
    ProjectView {
        project: Some(project.to_owned()),
        timelines: names(timelines),
        ..ProjectView::default()
    }
}

/// The first step of a request that finds Resolve like this.
fn first_step(view: &ProjectView) -> NextStep {
    TimelineSearch::default().next_step(view)
}

/// The question about a project or a timeline, and the exact names it offers.
fn asked(view: &ProjectView) -> (String, Vec<String>) {
    let step = first_step(view);
    let (NextStep::AskProject { offers, question } | NextStep::AskTimeline { offers, question }) =
        step
    else {
        panic!("no question: {step:?}");
    };
    (question, offers.into_iter().map(|offer| offer.name).collect())
}

#[test]
fn a_view_is_made_only_from_answers() {
    let projects = || Names { names: names(&["Holiday"]), current: Some("Party".to_owned()) };
    let cuts = Names { names: names(&["Cut 1", "Cut 2"]), current: Some("Cut 2".to_owned()) };
    let view = ProjectView {
        project: Some("Party".to_owned()),
        recent: names(&["Holiday"]),
        timelines: names(&["Cut 1", "Cut 2"]),
        current_timeline: Some("Cut 2".to_owned()),
    };
    assert_eq!(ProjectView::read(projects(), Ok(cuts)), Ok(view));

    let refused = |code| Failure::Refused { code, message: String::new() };
    // It was closed between the two.
    let closed = ProjectView::read(projects(), Err(refused(Code::NoProject)));
    assert_eq!(closed, Ok(manager(&["Holiday"])));
    for failure in [refused(Code::NoAnswer), refused(Code::NoResolve), Failure::TimedOut] {
        assert_eq!(ProjectView::read(projects(), Err(failure.clone())), Err(failure));
    }
}

#[test]
fn the_project_manager_asks_which_recent_project() {
    let two = asked(&manager(&["Beach Edit", "Wedding"]));
    assert_eq!(two.0, "Which project, Beach Edit or Wedding?");
    assert_eq!(two.1, ["Beach Edit", "Wedding"]);
    let five = asked(&manager(&["A", "B", "C", "D", "E"]));
    assert_eq!(five.0, "Which project? There are 5, such as A, B or C.", "any of them will do");
    assert_eq!(five.1.len(), MAX_OFFERED);
    assert_eq!(asked(&manager(&["Beach Edit"])).0, "Open the project Beach Edit?");
    assert_eq!(first_step(&manager(&[])), NextStep::Say(NO_PROJECT));
}

#[test]
fn the_empty_project_behind_the_project_manager_is_not_the_users() {
    let behind = |project: &str, recent: &[&str]| ProjectView {
        project: Some(project.to_owned()),
        ..manager(recent)
    };
    let (question, _) = asked(&behind("Untitled Project", &["Beach Edit", "Wedding"]));
    assert_eq!(question, "Which project, Beach Edit or Wedding?");
    assert_eq!(first_step(&behind("Untitled Project", &[])), NextStep::Say(NO_PROJECT));
    // In another language, a new project of the user's own, or one saved under that name.
    let (question, _) = asked(&behind("Unbenanntes Projekt", &["Beach Edit", "Wedding"]));
    assert_eq!(question, "This project has no timeline. Which project, Beach Edit or Wedding?");
    let (question, offered) = asked(&behind("Wedding", &["Beach Edit", "Wedding"]));
    assert_eq!(question, "This project has no timeline. Open the project Beach Edit?");
    assert_eq!(offered, ["Beach Edit"], "not the one that is open");
    let (question, _) = asked(&behind("A", &["A", "B", "C", "D", "E"]));
    assert_eq!(
        question,
        "This project has no timeline. Which project? There are 4, such as B, C or D."
    );
    for own in ["Wedding", "Untitled Project"] {
        assert_eq!(first_step(&behind(own, &[own])), NextStep::Say(NO_TIMELINE), "{own}");
    }
}

#[test]
fn several_timelines_with_none_current_are_asked_about() {
    let (question, offered) = asked(&open("Beach Edit", &["Main", "Trailer"]));
    assert_eq!(question, "Which timeline, Main or Trailer?");
    assert_eq!(offered, ["Main", "Trailer"]);
    let (question, offered) = asked(&open("Beach Edit", &["T1", "T2", "T3", "T4", "T5"]));
    assert_eq!(question, "Which timeline? There are 5, such as T1, T2 or T3.");
    assert_eq!(offered, ["T1", "T2", "T3"]);
    let (question, offered) = asked(&open("Beach Edit", &["\u{7}", " "]));
    assert_eq!(question, "Which timeline? There are 2.");
    assert_eq!(offered, names(&[]));
}

#[test]
fn a_current_or_only_timeline_needs_no_question() {
    let current = ProjectView {
        current_timeline: Some("Main".to_owned()),
        ..open("Beach Edit", &["Main", "Trailer"])
    };
    assert_eq!(first_step(&current), NextStep::GoOn);
    let only = open("Beach Edit", &["Main"]);
    assert_eq!(first_step(&only), NextStep::UseTimeline("Main".to_owned()));
}

#[test]
fn a_project_is_asked_for_once_whatever_comes_of_it() {
    let manager = manager(&["Beach Edit", "Wedding"]);
    let behind = ProjectView { project: Some("Untitled Project".to_owned()), ..manager.clone() };
    for before in [&manager, &behind] {
        let mut search = TimelineSearch::default();
        assert!(matches!(search.next_step(before), NextStep::AskProject { .. }));
        assert_eq!(search.clone().next_step(before), NextStep::Say(NOT_OPENED));
        // It opened, and there is nothing in it. "Wedding" is not offered now.
        let empty = ProjectView { recent: names(&["Wedding"]), ..open("Beach Edit", &[]) };
        assert_eq!(search.clone().next_step(&empty), NextStep::Say(NO_TIMELINE));
        let loaded = open("Beach Edit", &["Main", "Trailer"]);
        assert!(matches!(search.next_step(&loaded), NextStep::AskTimeline { .. }));
    }
    // The one that was open has gone, and the other did not come.
    let mut search = TimelineSearch::default();
    let left = ProjectView { project: Some("Wedding".to_owned()), ..manager.clone() };
    assert!(matches!(search.next_step(&left), NextStep::AskProject { .. }));
    assert_eq!(search.next_step(&manager), NextStep::Say(NO_PROJECT));
}

#[test]
fn a_timeline_is_chosen_once_whatever_comes_of_it() {
    for timelines in [&["Main"][..], &["Main", "Trailer"]] {
        let view = open("Beach Edit", timelines);
        let mut search = TimelineSearch::default();
        assert!(!matches!(search.next_step(&view), NextStep::Say(_)));
        assert_eq!(search.next_step(&view), NextStep::Say(NOT_SWITCHED));
        let current = ProjectView { current_timeline: Some("Main".to_owned()), ..view };
        assert_eq!(search.next_step(&current), NextStep::GoOn);
    }
}

#[test]
fn names_are_said_plainly_and_loaded_exactly() {
    let view = manager(&["Beach\u{202e}  Edit\n", "Wed\u{ad}ding"]);
    let NextStep::AskProject { offers, question } = first_step(&view) else {
        panic!("no question");
    };
    let said: Vec<&str> = offers.iter().map(|offer| offer.said.as_str()).collect();
    assert_eq!(said, ["Beach Edit", "Wedding"]);
    assert_eq!(offers[0].name, "Beach\u{202e}  Edit\n");
    assert_eq!(question, "Which project, Beach Edit or Wedding?");
}

#[test]
fn a_name_that_shows_nothing_is_not_offered() {
    let blank = ["   ", "\u{200b}", "\u{3164}\u{ad}", "\u{2800}\u{fe0f}\n"];
    assert_eq!(first_step(&manager(&blank)), NextStep::Say(NO_PROJECT));
    let (question, offered) = asked(&manager(&[&blank[..], &["Wedding"]].concat()));
    assert_eq!(question, "Which project? There are 5, such as Wedding.");
    assert_eq!(offered, ["Wedding"]);
    // Joiners, fillers, soft hyphens, blank braille and variation selectors.
    let unseen = "\u{ad}\u{34f}\u{115f}\u{1160}\u{180b}\u{180e}\u{180f}\u{200b}\u{200c}\u{200d}\
                  \u{2800}\u{3164}\u{fe00}\u{fe0f}\u{ffa0}";
    for c in unseen.chars() {
        let name = format!("Wed{c}ding{c}");
        assert_eq!(asked(&manager(&[&name])).0, "Open the project Wedding?", "{c:?}");
    }
}

#[test]
fn versions_of_a_long_name_are_told_apart() {
    let versions = [
        "ACME_ProductLaunch_2026_Interview_Master_v01",
        "ACME_ProductLaunch_2026_Interview_Master_v02",
    ];
    let (question, offered) = asked(&open("Beach Edit", &versions));
    assert_eq!(
        question,
        "Which timeline, ACME_ProductLaunch_2026 \u{2026} Master_v01 or \
         ACME_ProductLaunch_2026 \u{2026} Master_v02?"
    );
    assert_eq!(offered, versions);
    let one = |name: &str| asked(&manager(&[name])).0;
    assert_eq!(
        one("Smith Johnson Wedding Ceremony Full Length v2"),
        "Open the project Smith Johnson Wedding \u{2026} Full Length v2?"
    );
    let letters: String = ('a'..='z').chain('A'..='Z').collect();
    assert_eq!(
        one(&letters),
        "Open the project abcdefghijklmnopqrstuv \u{2026} LMNOPQRSTUVWXYZ?",
        "one long word"
    );
}

#[test]
fn a_long_name_is_cut_after_a_whole_word() {
    let one = |name: &str| asked(&manager(&[name])).0;
    assert_eq!(
        one("Rodriguez Smith Wedding Ceremony Full Length v2"),
        "Open the project Rodriguez Smith Wedding \u{2026} Full Length v2?",
        "a word that ends where the room does"
    );
    assert_eq!(
        one("Smith Johnson - Engagement Party Full Length v2"),
        "Open the project Smith Johnson \u{2026} Full Length v2?",
        "a dash is no word"
    );
}

#[test]
fn a_name_that_fits_is_said_whole() {
    let question = |second: usize| {
        let name = format!("{} {}", "x".repeat(20), "y".repeat(second));
        (asked(&manager(&[&name])).0, name)
    };
    let (fits, name) = question(19);
    assert_eq!(fits, format!("Open the project {name}?"));
    let (cut, _) = question(20);
    assert_eq!(cut, format!("Open the project {} \u{2026} {}?", "x".repeat(20), "y".repeat(15)));
}

#[test]
fn names_that_sound_the_same_are_offered_once() {
    let twins = ["beach edit", "Beach  Edit", "Beach\u{200b} Edit", "Wedding"];
    let (question, offered) = asked(&manager(&twins));
    assert_eq!(question, "Which project? There are 4, such as beach edit or Wedding.");
    assert_eq!(offered, ["beach edit", "Wedding"], "the first of them");
}

#[test]
fn a_question_that_grows_too_long_offers_less() {
    let recent = |last: usize| vec!["x".repeat(40), "y".repeat(40), "z".repeat(last)];
    let (question, offered) = asked(&ProjectView { recent: recent(38), ..ProjectView::default() });
    assert_eq!((question.chars().count(), offered.len()), (MAX_QUESTION_CHARS, 3));
    let (question, offered) = asked(&ProjectView { recent: recent(39), ..ProjectView::default() });
    assert_eq!(offered, recent(39)[..2]);
    let two = format!("{} or {}", "x".repeat(40), "y".repeat(40));
    assert_eq!(question, format!("Which project? There are 3, such as {two}."));
    let accents = ["\u{e9}", "\u{f1}", "\u{f8}"].map(|letter| letter.repeat(38));
    let (question, offered) = asked(&ProjectView { recent: accents.to_vec(), ..manager(&[]) });
    assert_eq!(offered, accents, "characters count, not bytes");
    assert!(question.len() > MAX_QUESTION_CHARS, "{question}");
}

/// What Resolve shows, whatever a request just did.
fn views() -> impl Strategy<Value = ProjectView> {
    (
        prop::option::of("[a-zA-Z ]{0,20}"),
        prop::collection::vec(".{0,60}", 0..6),
        prop::collection::vec("\\PC{0,60}", 0..6),
        prop::option::weighted(0.1, "[a-z]{1,5}"),
    )
        .prop_map(|(project, recent, timelines, current_timeline)| ProjectView {
            project,
            recent,
            timelines,
            current_timeline,
        })
}

proptest! {
    #[test]
    fn a_question_is_short_and_its_names_are_the_projects_own(view in views()) {
        if let NextStep::AskProject { offers, question }
        | NextStep::AskTimeline { offers, question } = first_step(&view)
        {
            prop_assert!(question.chars().count() <= MAX_QUESTION_CHARS, "{question}");
            prop_assert!(!question.chars().any(char::is_control), "{question}");
            prop_assert!(offers.len() <= MAX_OFFERED);
            for Offer { name, said } in &offers {
                prop_assert!(view.recent.contains(name) || view.timelines.contains(name));
                prop_assert!(question.contains(said.as_str()) && !said.is_empty());
                prop_assert!(said.chars().count() <= MAX_NAME_CHARS, "{said}");
            }
        }
    }

    #[test]
    fn a_request_ends_after_at_most_two_choices(views in prop::collection::vec(views(), 3)) {
        let mut search = TimelineSearch::default();
        let ends = |step: NextStep| matches!(step, NextStep::GoOn | NextStep::Say(_));
        prop_assert!(views.iter().any(|view| ends(search.next_step(view))));
    }
}
