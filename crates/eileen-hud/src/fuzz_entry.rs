//! The entry point of the `hud_line` fuzz target (BUILD.md section 4.7): HUD protocol lines. The
//! same bytes are read as a core-to-HUD state line and as a HUD-to-core input line, and a state
//! is drawn as the HUD process draws it. Its seed corpus under `fuzz/corpus/hud_line/` replays as
//! an ordinary test (`it::fuzz_corpus`). It returns `Err` naming the invariant an input broke and
//! never panics, because the HUD process links it.

use std::collections::BTreeSet;
use std::time::Duration;

use eileen_contracts::hud::{HudInput, HudPanel, HudState, RoutePanel};
use eileen_contracts::ids::WallTime;
use eileen_contracts::learn::RouteKind;
use eileen_contracts::record::BlobRef;
use serde_json::Value;

use crate::draw::{Frame, Item, Rect, Text};
use crate::layout::{CONSENT, Screen, blank};
use crate::protocol::{
    LineError, MAX_JOBS, MAX_LINE_BYTES, MAX_SUGGESTIONS, PROTOCOL_VERSION, decode_input,
    decode_state, encode_input, encode_state,
};
use crate::session::{Click, MIN_SETTLE, Session, UNMUTE_SETTLE};
use crate::text::{FixedWidth, TextMeasure};

/// The monitors a state is drawn on: an ordinary one, a dense one to its left, and one too small
/// for the HUD at its full size.
const SCREENS: [Screen; 3] = [
    Screen { work_area: Rect { x: 0, y: 0, w: 1920, h: 1040 }, dpi_pct: 100 },
    Screen { work_area: Rect { x: -3840, y: -200, w: 3840, h: 2100 }, dpi_pct: 250 },
    Screen { work_area: Rect { x: 0, y: 0, w: 300, h: 200 }, dpi_pct: 100 },
];

/// The least opacity of a strip that asks, percent.
const READABLE: u8 = 85;

/// One HUD protocol line, read both ways.
pub fn hud_line(data: &[u8]) -> Result<(), &'static str> {
    state_line_holds(data)?;
    input_line_holds(data)?;
    SCREENS.into_iter().try_for_each(|screen| frame_holds(data, screen))
}

/// A state the HUD accepts is drawn on the monitor and inside its two windows, all of it and while
/// the HUD hides. No point of the strip has two things to click, so one click never has two
/// meanings, a click on each control sends that control's input once it has settled, and one that
/// agrees to something is offered only beside everything that says what. The bypass mode always
/// shows while it is on, and is all that shows while the HUD hides.
fn frame_holds(data: &[u8], screen: Screen) -> Result<(), &'static str> {
    let Ok(state) = decode_state(data) else { return Ok(()) };
    [false, true].into_iter().try_for_each(|hidden| drawn_holds(data, &state, screen, hidden))
}

/// What the HUD draws of the `state` in `data`, all of it or while it is `hidden`.
fn drawn_holds(
    data: &[u8],
    state: &HudState,
    screen: Screen,
    hidden: bool,
) -> Result<(), &'static str> {
    let now = WallTime(1_765_000_000_000_000);
    let mut session = Session::new(screen, MIN_SETTLE, FixedWidth);
    session.hide(hidden, now);
    if session.state_line(data, now).is_err() {
        return Ok(());
    }
    let allowed = state.indicators.bypass.is_some();
    if session.shows() != (allowed || !hidden) {
        return Err("a HUD that hides shows only the bypass mode");
    }
    if !session.shows() {
        return Ok(());
    }
    let mut at = Duration::ZERO;
    let mut drawn = None;
    session.draw(|frame| {
        let controls = controls(frame, screen)?;
        let seen = Seen::new(frame);
        if !controls.iter().all(|(_, input)| agrees_to_shown(input, state, &seen)) {
            return Err("a click agrees to a text or a picture that does not show whole");
        }
        let ends = controls.iter().filter(|(_, input)| *input == HudInput::EndBypass).count();
        if ends != usize::from(allowed) || (allowed && !seen.any("Everything allowed")) {
            return Err("the bypass mode is on without its bar, or off with it");
        }
        if hidden && (controls.len() > ends || !frame.overlay.items.is_empty()) {
            return Err("more than the bypass mode's bar shows while the HUD hides");
        }
        drawn = Some(controls);
        Ok(at)
    })?;
    for (rect, input) in drawn.ok_or("an accepted state draws nothing")? {
        at += UNMUTE_SETTLE;
        let Click::Send(line) = session.click(rect.x, rect.y, true, at) else {
            return Err("a settled control does not take a click");
        };
        if decode_input(&line).map_or(true, |line| line.input != input) {
            return Err("a click does not send the control's input");
        }
    }
    Ok(())
}

/// The strip's controls, in a frame that keeps to its monitor and its windows.
fn controls(frame: &Frame, screen: Screen) -> Result<Vec<(Rect, HudInput)>, &'static str> {
    for window in [&frame.overlay, &frame.strip] {
        if !inside(&window.bounds, &screen.work_area) {
            return Err("a window reaches past the monitor's work area");
        }
        if !window.items.iter().all(|item| inside(item.rect(), &window.bounds)) {
            return Err("something is drawn outside its window");
        }
    }
    if frame.overlay.hits().next().is_some() {
        return Err("the click-through window has something to click");
    }
    let mut controls: Vec<(Rect, HudInput)> = Vec::new();
    for (rect, input) in frame.strip.hits() {
        if controls.iter().any(|(other, _)| overlap(rect, other)) {
            return Err("a point of the strip has two things to click");
        }
        controls.push((*rect, input.clone()));
    }
    Ok(controls)
}

/// Whether the strip shows what a click that sends `input` agrees to, as the core wrote it. A
/// contact sheet's captions may be cut, because the user picks by the image. The words on Eileen's
/// own buttons are not looked for, and a character that draws nothing counts as shown where it was
/// drawn; the tests of `layout` cover both.
fn agrees_to_shown(input: &HudInput, state: &HudState, seen: &Seen<'_>) -> bool {
    match (input, &state.panel) {
        (HudInput::Approve(id), _) => {
            state.approvals.iter().any(|open| open.id == *id && seen.text(&open.summary))
        }
        (HudInput::RunHeardLine { .. }, _) => {
            state.heard.as_ref().is_some_and(|heard| seen.text(heard.text.get()))
        }
        (
            HudInput::ConsentOwnVoice { ticked: true }
            | HudInput::FirstRun { consent_own_voice: true, .. },
            _,
        ) => seen.text(CONSENT),
        (
            HudInput::Answer { option, .. },
            Some(HudPanel::Confirm { image, question, options, .. }),
        ) => {
            let option = options.get(usize::from(*option));
            seen.text(question)
                && option.is_some_and(|option| seen.text(option))
                && image.as_ref().is_none_or(|image| seen.images.contains(image))
        }
        (HudInput::Answer { option, .. }, Some(HudPanel::ContactSheet { items, .. })) => {
            let item = items.get(usize::from(*option));
            item.is_some_and(|item| seen.images.contains(&item.image))
        }
        (HudInput::Fix { .. }, Some(HudPanel::Error { sentence, fix_label, .. })) => {
            let label = fix_label.as_deref().unwrap_or_default();
            seen.text(sentence) && (blank(label) || seen.text(label))
        }
        (HudInput::Answer { option, .. }, Some(HudPanel::VoicePicker { voices, .. })) => {
            voices.get(usize::from(*option)).is_some_and(|voice| seen.text(voice))
        }
        (HudInput::AcceptRoute { .. }, Some(HudPanel::RouteProposal(route))) => {
            route_shows(route, seen)
        }
        (HudInput::ApproveDraft { .. }, Some(HudPanel::DraftReview { text, .. })) => {
            text.get().lines().all(|line| seen.text(line))
        }
        (HudInput::ApproveSkillLine { line, .. }, Some(HudPanel::DraftReview { text, .. })) => {
            let mut lines = text.get().lines().zip(1_u32..);
            lines.any(|(content, number)| number == *line && seen.text(content))
        }
        _ => true,
    }
}

/// What the user sees on the strip: nothing when it is too faint to read.
#[derive(Default)]
struct Seen<'f> {
    /// The texts whose boxes have room for all of their lines, each as [`visible`] reads it.
    texts: BTreeSet<String>,
    /// The images.
    images: BTreeSet<&'f BlobRef>,
}

impl<'f> Seen<'f> {
    fn new(frame: &'f Frame) -> Self {
        let mut seen = Self::default();
        let readable = frame.strip.opacity_pct >= READABLE;
        for item in frame.strip.items.iter().filter(|_| readable) {
            match item {
                Item::Text(text) if roomy(text) => {
                    seen.texts.insert(visible(&text.content));
                }
                Item::Image { blob, .. } => {
                    seen.images.insert(blob);
                }
                Item::Text(_)
                | Item::Fill { .. }
                | Item::Stroke { .. }
                | Item::Icon { .. }
                | Item::Thumbnail { .. }
                | Item::Hit { .. } => {}
            }
        }
        seen
    }

    /// Whether all of `text` shows.
    fn text(&self, text: &str) -> bool {
        self.texts.contains(&visible(text))
    }

    /// Whether all of a text that begins with `start` shows.
    fn any(&self, start: &str) -> bool {
        let start = visible(start);
        self.texts.iter().any(|text| text.starts_with(&start))
    }
}

/// Whether a text's box has room for all of its lines.
fn roomy(text: &Text) -> bool {
    let extent = FixedWidth.measure(&text.content, text.rect.w, text.size, text.weight);
    let lines = extent.map_or(u32::MAX, |extent| extent.lines);
    lines <= u32::from(text.max_lines) && lines.saturating_mul(text.size) <= text.rect.h
}

/// Whether the strip shows every field of a route proposal that can be accepted: a server has a
/// package, and a guide has a link. Another field that says nothing may be left out, and so is the
/// publisher of a route that no registry vouches for.
fn route_shows(route: &RoutePanel, seen: &Seen<'_>) -> bool {
    let optional = |text: &str| blank(text) || seen.text(text);
    let (package, source) = (route.package.as_ref(), route.source_url.get());
    let package = match package {
        Some(package) => seen.text(package.get()),
        None => route.kind != RouteKind::AppMcp,
    };
    let publisher = !route.verified || route.publisher.as_deref().is_none_or(optional);
    let source = optional(source) && (route.kind != RouteKind::AppApi || !blank(source));
    seen.text(&route.app) && seen.text(route.server.get()) && package && publisher && source
}

/// A text without its spaces, and without the marks for the direction of Hebrew and Arabic, which
/// the layout may take out. Everything else in it has to be drawn.
fn visible(text: &str) -> String {
    let marks = ['\u{61c}', '\u{200e}', '\u{200f}', '\u{2066}', '\u{2068}', '\u{2069}'];
    text.chars().filter(|c| !c.is_whitespace() && !marks.contains(c)).collect()
}

/// Whether `inner` lies in `outer`, checked without the layout's own arithmetic.
fn inside(inner: &Rect, outer: &Rect) -> bool {
    let ([left, top, right, bottom], outer) = (edges(inner), edges(outer));
    left >= outer[0] && top >= outer[1] && right <= outer[2] && bottom <= outer[3]
}

/// Whether the two share a point.
fn overlap(a: &Rect, b: &Rect) -> bool {
    let ([left, top, right, bottom], b) = (edges(a), edges(b));
    left < b[2] && b[0] < right && top < b[3] && b[1] < bottom
}

/// The left, top, right and bottom edges.
fn edges(rect: &Rect) -> [i64; 4] {
    let (x, y) = (i64::from(rect.x), i64::from(rect.y));
    [x, y, x + i64::from(rect.w), y + i64::from(rect.h)]
}

/// An accepted state line kept every rule of the protocol module, and writes back to one line
/// that reads as the same state.
fn state_line_holds(data: &[u8]) -> Result<(), &'static str> {
    let Ok(state) = decode_state(data) else { return Ok(()) };
    accepted_body_holds(data)?;
    if state.jobs.len() > MAX_JOBS {
        return Err("a state with more jobs than the HUD draws was accepted");
    }
    if state.suggestions.len() > MAX_SUGGESTIONS {
        return Err("a state with more suggestions than the HUD draws was accepted");
    }
    match encode_state(&state) {
        // Writing may take more bytes than reading did, as it can for an input line.
        Err(LineError::TooLong { .. }) => Ok(()),
        Err(_) => Err("an accepted state could not be written"),
        Ok(line) => {
            written_line_holds(&line)?;
            if decode_state(&line).as_ref() == Ok(&state) {
                Ok(())
            } else {
                Err("a written state did not read back the same")
            }
        }
    }
}

/// An accepted input line kept every rule of the protocol module, and writes back to one line
/// that reads as the same input with the same `physical` flag.
fn input_line_holds(data: &[u8]) -> Result<(), &'static str> {
    let Ok(read) = decode_input(data) else { return Ok(()) };
    accepted_body_holds(data)?;
    if read.v != PROTOCOL_VERSION {
        return Err("an input line of another version was accepted");
    }
    match encode_input(&read.input, read.physical) {
        // Writing can take more bytes than reading did: `1e2` in a typed setting value is
        // written back as `100.0`.
        Err(LineError::TooLong { .. }) => Ok(()),
        Err(_) => Err("an accepted input could not be written"),
        Ok(line) => {
            written_line_holds(&line)?;
            if decode_input(&line).as_ref() == Ok(&read) {
                Ok(())
            } else {
                Err("a written input did not read back the same")
            }
        }
    }
}

/// The body of an accepted line is within the limit, holds no line break and carries
/// version 1. Checked here without the protocol module's own reader.
fn accepted_body_holds(data: &[u8]) -> Result<(), &'static str> {
    let body =
        data.strip_suffix(b"\n").map_or(data, |body| body.strip_suffix(b"\r").unwrap_or(body));
    if body.len() > MAX_LINE_BYTES {
        return Err("a line over the limit was accepted");
    }
    if body.contains(&b'\n') {
        return Err("a line holding a line break was accepted");
    }
    let version =
        serde_json::from_slice::<Value>(body).ok().and_then(|line| line.get("v")?.as_u64());
    if version != Some(u64::from(PROTOCOL_VERSION)) {
        return Err("a line without version 1 was accepted");
    }
    Ok(())
}

/// A written line is one line within the limit, ended by `\n`.
fn written_line_holds(line: &[u8]) -> Result<(), &'static str> {
    let Some(body) = line.strip_suffix(b"\n") else {
        return Err("a written line does not end with a line break");
    };
    if body.contains(&b'\n') {
        return Err("a written line holds a second line break");
    }
    if body.len() > MAX_LINE_BYTES {
        return Err("a written line is over the limit");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use eileen_contracts::hud::FirstRunChoice;
    use eileen_contracts::ids::{RouteProposalId, SkillId, Untrusted};

    use super::*;
    use crate::draw::{Align, Keep, Layer, Rgba, Weight};
    use crate::layout::{Standing, layout};

    #[test]
    fn only_a_text_that_can_be_read_to_its_end_counts_as_shown() {
        // A character of size 18 is 10.8 pixels wide here, so nine of them fit on a line.
        let text = |content: &str, max_lines: u8, h: u32| {
            Item::Text(Text {
                rect: Rect { x: 0, y: 0, w: 100, h },
                content: content.to_owned(),
                size: 18,
                weight: Weight::Regular,
                colour: Rgba([255; 4]),
                max_lines,
                keep: Keep::First,
                align: Align::Start,
            })
        };
        let shown = |item: Item, opacity_pct: u8| {
            let layer =
                |items| Layer { bounds: Rect { x: 0, y: 0, w: 100, h: 100 }, opacity_pct, items };
            let frame = Frame { overlay: layer(Vec::new()), strip: layer(vec![item]) };
            !Seen::new(&frame).texts.is_empty()
        };
        assert!(shown(text("send the file", 2, 36), 85));
        assert!(!shown(text("send the file", 1, 36), 85), "its last line is cut");
        assert!(!shown(text("send the file", 2, 35), 85), "its box is too low");
        assert!(!shown(text("send the file", 2, 36), 84), "it is too faint");
    }

    /// What is on the strip of the seed `name` that a click on `input` needs to be there.
    fn needs(name: &str, input: &HudInput) -> Vec<String> {
        let corpus = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fuzz/corpus/hud_line/");
        let state = decode_state(&std::fs::read(format!("{corpus}{name}")).unwrap()).unwrap();
        let frame = layout(&state, Standing::Latest, &SCREENS[0], WallTime(0), &FixedWidth);
        assert!(frame.strip.hits().any(|(_, offered)| offered == input), "{name}: {input:?}");
        assert!(agrees_to_shown(input, &state, &Seen::new(&frame)), "{name}: {input:?}");
        let mut needed = Vec::new();
        for (at, item) in frame.strip.items.iter().enumerate() {
            let mut without = frame.clone();
            without.strip.items.remove(at);
            if !agrees_to_shown(input, &state, &Seen::new(&without)) {
                needed.push(match item {
                    Item::Text(text) => text.content.clone(),
                    Item::Image { .. } => "the picture".to_owned(),
                    Item::Fill { .. }
                    | Item::Stroke { .. }
                    | Item::Icon { .. }
                    | Item::Thumbnail { .. }
                    | Item::Hit { .. } => panic!("{name}: {input:?} needs {item:?}"),
                });
            }
        }
        needed
    }

    #[test]
    fn a_click_needs_everything_that_it_agrees_to() {
        let approval = "appr_01K8ZQ3V2X4Y5Z6A7B8C9D0E01".parse().unwrap();
        let summary = "Send the email to Sam:\n\"See you at 9\"";
        assert_eq!(needs("state-approvals", &HudInput::Approve(approval)), [summary]);
        assert_eq!(needs("state-approvals", &HudInput::Deny(approval)), [""; 0]);
        let turn = "turn_01K8ZQ3V2X4Y5Z6A7B8C9D0E1F".parse().unwrap();
        let heard = "do you want coffee before we go to the meeting";
        assert_eq!(needs("state-not-for-me", &HudInput::RunHeardLine { turn }), [heard]);

        let answer = HudInput::Answer { id: 41, option: 1 };
        let asked = ["the picture", "Sharpen this face?", "No, the other one"];
        assert_eq!(needs("state-confirm", &answer), asked);
        assert_eq!(
            needs("state-contacts", &HudInput::Answer { id: 42, option: 1 }),
            ["the picture"]
        );
        let sentence = "The render failed because the disk is full.";
        assert_eq!(needs("state-fix", &HudInput::Fix { error: 9 }), [sentence, "Free some space"]);

        let skill: SkillId = "rename-photos".parse().unwrap();
        let held = HudInput::ApproveSkillLine { skill: skill.clone(), line: 4 };
        assert_eq!(needs("state-draft-held", &held), ["Open the folder."]);
        let whole = needs("state-draft-whole", &HudInput::ApproveDraft { skill });
        let lines =
            ["name: rename-photos", "Open the folder.", "", "Rename every photo to its day."];
        assert_eq!(whole, lines, "all but the two lines that say the same, `---`");

        let ticked =
            HudInput::FirstRun { choice: FirstRunChoice::Surprise, consent_own_voice: true };
        assert_eq!(needs("state-first-run", &ticked), [CONSENT]);
        let empty = HudInput::ConsentOwnVoice { ticked: false };
        assert_eq!(needs("state-first-run", &empty), [""; 0], "consent is taken back at once");

        let proposal = "route_01K8ZQ3V2X4Y5Z6A7B8C9D0E01".parse().unwrap();
        let fields = [
            "io.github.someone/resolve-mcp",
            "DaVinci Resolve",
            "GitHub user someone",
            "@bmd/resolve-mcp@1.2.0 (npm)",
            "https://github.com/someone/resolve-mcp",
        ];
        assert_eq!(needs("state-route", &HudInput::AcceptRoute { proposal }), fields);
        let voice = needs("state-voices", &HudInput::Answer { id: 12, option: 2 });
        assert_eq!(voice, ["Ada\n4 Someone else's"]);
    }

    #[test]
    fn a_route_is_shown_by_what_accepting_it_uses() {
        let route = |kind, verified, package: Option<&str>, source_url: &str| RoutePanel {
            proposal: RouteProposalId::from_parts(8, 4),
            app: "Resolve".to_owned(),
            kind,
            server: Untrusted::new("resolve-mcp".to_owned()),
            publisher: Some("com.example".to_owned()),
            from_app_vendor: false,
            verified,
            package: package.map(|package| Untrusted::new(package.to_owned())),
            source_url: Untrusted::new(source_url.to_owned()),
            note: Untrusted::new("A note.".to_owned()),
        };
        let shows = |route: &RoutePanel, said: &[&str]| {
            let texts = said.iter().map(|text| visible(text)).collect();
            route_shows(route, &Seen { texts, ..Seen::default() })
        };
        let (names, link) = (["Resolve", "resolve-mcp"], "https://example.com");
        let server = route(RouteKind::AppMcp, true, Some("a@1"), "");
        assert!(shows(&server, &["Resolve", "resolve-mcp", "com.example", "a@1"]), "no link");
        assert!(!shows(&server, &["Resolve", "resolve-mcp", "a@1"]), "its publisher");
        let nameless = RoutePanel { publisher: Some("\u{200b}".to_owned()), ..server };
        assert!(shows(&nameless, &["Resolve", "resolve-mcp", "a@1"]), "it says nothing");
        let elsewhere = route(RouteKind::AppMcp, false, None, "");
        assert!(!shows(&elsewhere, &names), "nothing to install");
        let guide = route(RouteKind::AppApi, false, None, link);
        assert!(shows(&guide, &["Resolve", "resolve-mcp", link]), "nobody checked the publisher");
        assert!(!shows(&guide, &names), "its link");
        assert!(!shows(&route(RouteKind::AppApi, false, None, " "), &names), "nothing to keep");
        assert!(shows(&route(RouteKind::DeepLink, false, None, ""), &names));
    }
}
