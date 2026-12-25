use serde_json::json;

use super::*;

const SECOND: Duration = Duration::from_secs(1);

fn read(limit: u16) -> Body {
    json!({ "limit": limit }).as_object().unwrap().clone()
}

fn page(entries: usize) -> Body {
    json!({ "entries": vec![0; entries] }).as_object().unwrap().clone()
}

impl Limit {
    /// How many entries a page gets that wants as many as it may.
    fn most(&self) -> Value {
        let mut all = read(MAX_ENTRIES);
        self.cut(&mut all);
        all["limit"].clone()
    }
}

#[test]
fn a_page_asks_for_as_much_as_came_in_time() {
    let mut limit = Limit::default();
    assert_eq!(limit.most(), MAX_ENTRIES);
    // What came, how long it took, and what is asked for next.
    for (came, took, next) in [
        (8, 4 * SECOND, 256),
        (8, 13 * SECOND, 3),
        // There were no more, so that says little.
        (1, 3 * SECOND, 3),
        (0, SECOND, 3),
        (3, SECOND, 15),
        (1, 9 * SECOND, 1),
        (1, SECOND / 20, 100),
        (100, Duration::ZERO, 256),
    ] {
        limit.learn(Some(&Ok(page(came))), took);
        assert_eq!(limit.most(), next, "after {came} in {took:?}");
    }
}

#[test]
fn after_a_late_page_the_next_asks_for_one_entry() {
    let mut limit = Limit::default();
    let refusal = Err(Refusal::new("no", ""));
    limit.learn(Some(&refusal), 10 * SECOND);
    assert_eq!(limit.most(), MAX_ENTRIES, "a refusal says nothing about how much fits");
    limit.learn(None, 20 * SECOND);
    assert_eq!(limit.most(), 1);
    limit.learn(Some(&refusal), Duration::ZERO);
    assert_eq!(limit.most(), 1, "nor does one that comes at once");
}

#[test]
fn nobody_gets_more_than_they_want() {
    let mut limit = Limit::default();
    limit.learn(Some(&Ok(page(10))), 10 * SECOND);
    for (wanted, gets) in [(1, 1), (5, 5), (6, 5)] {
        let mut wants = read(wanted);
        limit.cut(&mut wants);
        assert_eq!(wants, read(gets));
    }
    let unclear = json!({ "limit": "all" }).as_object().unwrap().clone();
    let mut same = unclear.clone();
    limit.cut(&mut same);
    assert_eq!(same, unclear, "its computer says what is wrong with it");
}
