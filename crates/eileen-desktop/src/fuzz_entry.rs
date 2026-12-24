//! Entry points for the fuzz targets this crate owns (BUILD.md section 4.7): `key_chord`, the chord
//! text of a worker's `desktop_press_keys` call through [`Chord::parse`] and the [`KeyPolicy`], and
//! `address_bar`, a browser's address-bar text through [`bar_host`] and [`loaded_page`]. The seed corpora under
//! `fuzz/corpus/<target>/` replay through these functions as ordinary tests (`it::fuzz_corpus`).
//! Each returns `Ok` for every input that keeps the invariants it guards and `Err` naming the
//! broken one; it never panics, because the `eileen-desktop` binary links this crate.

use eileen_contracts::config::{DictationConfig, HotkeysConfig};
use eileen_contracts::jobs::Tier;
use eileen_platform::InputEvent;

use crate::address::{MAX_HOST, bar_host, loaded_page};
use crate::keys::{Chord, KeyPolicy, Modifiers};

/// Chord text, decoded lossily: when it parses, its canonical spelling reads back to the same
/// chord, its events let go of every key they press in reverse order, and holding another
/// modifier gives a chord that reads back too and never lowers its tier under a policy with
/// every hotkey bound.
pub fn key_chord(data: &[u8]) -> Result<(), &'static str> {
    let Ok(chord) = Chord::parse(&String::from_utf8_lossy(data)) else { return Ok(()) };
    if Chord::parse(&chord.to_string()) != Ok(chord) {
        return Err("a chord did not read back from its canonical spelling");
    }
    let mut held = Vec::new();
    for event in chord.events() {
        match event {
            InputEvent::Key { key, down: true } => held.push(key),
            InputEvent::Key { key, down: false } => {
                if held.pop() != Some(key) {
                    return Err("a chord let a key go out of order");
                }
            }
            InputEvent::Char(_)
            | InputEvent::MouseMove(_)
            | InputEvent::Button { .. }
            | InputEvent::Wheel { .. } => return Err("a chord sent an event other than a key"),
        }
    }
    if !held.is_empty() {
        return Err("a chord left a key held");
    }
    let hotkeys = HotkeysConfig {
        approve: Some("ctrl+alt+y".to_owned()),
        deny: Some("ctrl+alt+n".to_owned()),
        hands_off: Some("ctrl+alt+h".to_owned()),
        ..HotkeysConfig::default()
    };
    let dictation = DictationConfig { key: Some("rctrl".to_owned()), ..DictationConfig::default() };
    let policy = KeyPolicy::new(&hotkeys, &dictation);
    for opened in [false, true] {
        let tier = policy.verdict(chord, opened).tier(Tier::Reversible);
        for extra in [Modifiers::CTRL, Modifiers::ALT, Modifiers::SHIFT, Modifiers::WIN] {
            let more = chord.holding(extra);
            if Chord::parse(&more.to_string()) != Ok(more) {
                return Err("a chord holding another modifier did not read back");
            }
            if policy.verdict(more, opened).tier(Tier::Reversible) < tier {
                return Err("holding another modifier lowered a chord's tier");
            }
        }
    }
    Ok(())
}

/// Text read from a browser, decoded lossily, as its address bar and as the value of its page: a
/// focused bar gives nothing; a host is ASCII in lower case, within the length limit and holds no
/// character that ends an authority, starts a port, names a user or escapes a byte (outside an
/// IPv6 address's brackets, no colon); and a loaded page's address is the text itself, whose host
/// the bar gives too.
pub fn address_bar(data: &[u8]) -> Result<(), &'static str> {
    let text = String::from_utf8_lossy(data);
    if bar_host(&text, true).is_some() {
        return Err("a focused bar gave a host");
    }
    let shown = bar_host(&text, false);
    let page = loaded_page(&text);
    for host in shown.iter().chain(page.as_ref().map(|page| &page.host)) {
        let host = host.get();
        let v6 = host.starts_with('[');
        let allowed = |c: char| match c {
            'a'..='z' | '0'..='9' | '-' | '_' | '.' => true,
            c => v6 && matches!(c, '[' | ':' | ']'),
        };
        if host.is_empty() || host.len() > MAX_HOST || !host.chars().all(allowed) {
            return Err("a host was empty, too long or held a character no host holds");
        }
    }
    let Some(page) = page else { return Ok(()) };
    if page.url.is_some_and(|url| *url.get() != text) {
        return Err("a loaded page's address was not the text it was read from");
    }
    if shown != Some(page.host) {
        return Err("the bar and the page gave different hosts for one address");
    }
    Ok(())
}
