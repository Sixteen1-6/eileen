use super::*;

/// How many ids the runs have, and that no run is over the model's maximum or empty.
fn total(runs: &[Vec<i64>]) -> usize {
    for run in runs {
        assert!((1..=MAX_IDS).contains(&run.len()), "a run of {}", run.len());
    }
    runs.iter().map(Vec::len).sum()
}

#[test]
fn a_clause_is_the_models_ids() {
    // From the table in Kokoro-82M's config.json.
    let expected = [50, 83, 54, 156, 31, 3, 16, 65, 156, 87, 123, 54, 46, 4];
    assert_eq!(runs("həlˈO, wˈɜɹld."), [expected]);
}

#[test]
fn a_long_clause_is_cut_at_a_pause_then_at_a_space_then_anywhere() {
    let words = "bˈʌTəɹ ".repeat(60);
    let paused = format!("{}, {words}", words.trim_end());
    let cut = runs(&paused);
    assert_eq!(cut.len(), 2);
    assert_eq!(cut.first().and_then(|run| run.last()), id(',').as_ref());
    let spaced = runs(&"bˈʌTəɹ ".repeat(100));
    assert_eq!(spaced.len(), 2);
    assert!(spaced.iter().all(|run| run.last() == id('ɹ').as_ref()), "a word was cut");
    assert_eq!(total(&spaced), 699 - 1);
    let solid = runs(&"b".repeat(1_200));
    assert_eq!((solid.len(), total(&solid)), (3, 1_200));
}

#[test]
fn an_early_pause_does_not_make_a_tiny_run() {
    let cut = runs(&format!("ˈO, {}", "bˈʌTəɹ ".repeat(100)));
    assert!(cut.first().is_some_and(|run| run.len() > MAX_IDS / 2));
}

#[test]
fn marks_and_unknown_characters_alone_are_no_run() {
    for silent in ["", " ", "...", "( )", "\u{4f60}", "\0"] {
        assert!(runs(silent).is_empty(), "{silent:?}");
    }
    assert_eq!(runs("  b\u{4f60}b  "), [[44, 44]]);
}
