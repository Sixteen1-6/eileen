//! What a page puts into another field than the one that it was for.
//!
//! On macOS 27 `WebKit` puts a text for an empty field where the cursor of its page is. The field has that
//! by then. But the page can fetch it back, and the user can click, in the very moment of the text. So
//! what the other fields hold is read before, and a text that went there is taken out again.

use crate::cursor::{Marked, Place};
use crate::ffi::Silence;
use crate::filling::{App, Held, Order, Search};
use crate::patience::Patience;
use crate::within::once_it_answers;

/// What the other fields of a page hold.
pub(crate) struct Others<One>(Vec<(One, String)>);

impl<One: Clone + PartialEq> Others<One> {
    pub(crate) const fn none() -> Self {
        Self(Vec::new())
    }

    pub(crate) fn of<A: App<One = One>>(
        app: &A,
        place: &Place<One>,
        patience: &Patience<'_>,
    ) -> Result<Self, Silence> {
        let mut others = Vec::new();
        if let Some(page) = place.pages.last() {
            for one in app.found(page, Search::Fields, patience)? {
                if one != place.field
                    && let Some(Held::Text(text)) = app.held(&one, patience)?
                {
                    others.push((one, text));
                }
            }
        }
        Ok(Self(others))
    }

    /// Takes a text out again that went into one of these, and answers whether that worked. Nothing, when
    /// it went into none of them.
    pub(crate) fn mend<A: App<One = One>>(
        &self,
        app: &A,
        text: &Held,
        patience: &Patience<'_>,
    ) -> Option<bool> {
        let Held::Text(text) = text else { return None };
        self.0.iter().find_map(|(one, before)| {
            let holds = || once_it_answers(|| app.held(one, patience));
            let Ok(Some(Held::Text(now))) = holds() else { return None };
            let (part, lost) = astray(text, before, &now)?;
            // Only this part, because a letter keeps its other words in italics and in colour then.
            let _late = app.does(one, Order::Replace(part, lost), patience);
            Some(holds() == Ok(Some(Held::Text(before.clone()))))
        })
    }
}

/// Where a text is in one that held `before` and holds `now`, and what it took the place of there.
/// Nothing, when anything else has changed as well.
fn astray<'a>(text: &str, before: &'a str, now: &str) -> Option<(Marked, &'a str)> {
    let mut starts = now.char_indices().map(|(start, _)| start);
    starts.find_map(|start| {
        let (first, rest) = now.split_at_checked(start)?;
        let after = rest.strip_prefix(text)?;
        let lost = before.strip_prefix(first)?.strip_suffix(after)?;
        let part = Marked { start: Marked::all(first).length, ..Marked::all(text) };
        (now != before).then_some((part, lost))
    })
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{Held, Marked, Others, astray};
    use crate::cursor::made_up::{Did, Happens, Kind, One, World};
    use crate::patience::Patience;

    use One::{Field, Mine, Next};

    fn text(text: &str) -> Held {
        Held::Text(text.to_owned())
    }

    /// Reads what the other fields of a page hold, has this one hold something else then, and says what
    /// became of that.
    fn mended(other: One, now: &str) -> (Option<bool>, Option<String>, Vec<(One, Did)>) {
        let world = World::new(Kind::WebKit, Some(Mine)).field("");
        let patience = Patience::until(&world.clock, Duration::from_secs(2));
        let others = Others::of(&world, &world.place(), &patience).unwrap();
        world.inside.borrow_mut().parts.get_mut(&other).unwrap().text = now.to_owned();
        let is_mended = others.mend(&world, &text("12"), &patience);
        (is_mended, world.text(other), world.did())
    }

    #[test]
    fn a_text_that_went_to_another_field_comes_out_again() {
        let begun = || Some("what I have begun".to_owned());
        let replaced = |start, length, by: &str| Did::Replace(start, length, by.to_owned());
        let did = vec![(Mine, replaced(5, 2, "I ha"))];
        assert_eq!(mended(Mine, "what 12ve begun"), (Some(true), begun(), did));
        let did = vec![(Mine, replaced(0, 2, "what I have begun"))];
        assert_eq!(mended(Mine, "12"), (Some(true), begun(), did));
        let did = vec![(Next, replaced(0, 2, ""))];
        assert_eq!(mended(Next, "12"), (Some(true), Some(String::new()), did));
        // Nothing went there, or the user has written on.
        for now in ["what I have begun", "what I have begun.", "what 12ve begun."] {
            assert_eq!(mended(Mine, now), (None, Some(now.to_owned()), vec![]));
        }
        // The field itself is where it was to go.
        assert_eq!(mended(Field, "12"), (None, Some("12".to_owned()), vec![]));
    }

    #[test]
    fn a_text_that_does_not_come_out_again_is_told() {
        let world = World::new(Kind::WebKit, Some(Mine)).field("");
        let patience = Patience::until(&world.clock, Duration::from_millis(500));
        let others = Others::of(&world, &world.place(), &patience).unwrap();
        let world =
            world.with(|inside| inside.parts.get_mut(&Mine).unwrap().text = "12".to_owned());
        let asked = world.asked.get();
        let world = world.at(asked + 1, Happens::Silent(10_000));
        let clock = Patience::until(&world.clock, Duration::from_millis(500));
        assert_eq!(others.mend(&world, &text("12"), &clock), Some(false));
        // What is in no page goes nowhere else.
        let own = World::new(Kind::Own, Some(Mine));
        let clock = Patience::until(&own.clock, Duration::from_millis(500));
        let others = Others::of(&own, &own.place(), &clock).unwrap();
        assert_eq!((others.mend(&own, &text("12"), &clock), own.asked.get()), (None, 0));
        assert_eq!(others.mend(&own, &Held::Number(12.0), &clock), None);
    }

    /// Nobody else says that the user's own field holds something wrong.
    #[test]
    fn a_text_is_looked_for_until_the_page_answers() {
        for nth in 0..3 {
            let world = World::new(Kind::WebKit, Some(Mine)).field("");
            let patience = Patience::until(&world.clock, Duration::from_secs(2)).briefly();
            let others = Others::of(&world, &world.place(), &patience).unwrap();
            let world = world.with(|inside| {
                inside.parts.get_mut(&Mine).unwrap().text = "what 12ve begun".to_owned();
            });
            let nth = world.asked.get() + nth;
            let world = world.at(nth, Happens::Silent(800));
            let patience = Patience::until(&world.clock, Duration::from_secs(2)).briefly();
            assert_eq!(others.mend(&world, &text("12"), &patience), Some(true), "{nth}");
            assert_eq!(world.text(Mine).as_deref(), Some("what I have begun"));
        }
    }

    #[test]
    fn a_text_that_went_astray_is_known_wherever_it_stands() {
        let part = |start, length| Marked { start, length };
        let of = |now| astray("12", "what I have begun", now);
        assert_eq!(of("what 12 begun"), Some((part(5, 2), "I have")));
        assert_eq!(of("12"), Some((part(0, 2), "what I have begun")));
        assert_eq!(of("what I have begun12"), Some((part(17, 2), "")));
        assert_eq!(of("12gun"), Some((part(0, 2), "what I have be")));
        // Nothing went there, or the user has written on.
        for now in ["what I have begun", "", "what 13 begun", "12.", "what 12 begin", "1212"] {
            assert_eq!(of(now), None, "{now}");
        }
        // Counted as apps count it.
        let of = astray("Zoë", "👩‍🚀 Ada", "👩‍🚀 Zoë");
        assert_eq!(of, Some((part(6, 3), "Ada")));
        assert_eq!(astray("a", "aab", "aaab"), Some((part(0, 1), "")));
        // It stood there before.
        assert_eq!(astray("I", "what I have begun", "what I have begun"), None);
    }
}
