//! The first run's row on the strip (BUILD.md section 2.8, the first run with a surprise path):
//! "getting ready" with its bar while the demo's lines render, the reveal's question, and the
//! choices on offer as buttons, with the consent box under "Show me something cool". A click on
//! the box or its sentence sends `HudInput::ConsentOwnVoice` with the other value; the core holds
//! the one tick, so a click, "yes, use my voice" and a HUD that restarts never disagree about it.
//! A choice sends `HudInput::FirstRun` with the box as it shows. Every choice, and ticking the
//! box, also work by voice, and the row says the phrases. The row is kept or cut whole, so the box
//! never shows without its whole sentence, and it is as high with the box ticked as with it empty,
//! so a tick never moves "Show me something cool" under the pointer that clicked the box.

use eileen_contracts::hud::{FirstRunChoice, FirstRunView, HudInput};

use super::strip::{CONTROL, button};
use super::{
    Column, Ctx, GAP, INNER, LINE, SMALL, SMALL_LINE, TEXT, bold, centred, lines_for, offset,
    portion, right, span, text,
};
use crate::draw::{Icon, Item, Rect};

/// The consent box's side, in device-independent pixels.
const BOX: u32 = 16;
/// The getting-ready bar's height.
const BAR: u32 = 4;
/// The width the consent sentence has beside its box.
const SENTENCE_WIDTH: u32 = INNER - BOX - GAP;
/// The consent box's sentence, worded so it does not spoil the surprise (BUILD.md section 2.8).
const CONSENT: &str = "Let Eileen use my voice to personalise how she sounds and listens. You can \
                       delete it any time.";
/// What to say to tick the box, while it is empty.
const TICK: &str = "Say \"yes, use my voice\" to tick the box.";
/// The reveal's question, which the user answers by voice.
const REVEAL: &str =
    "That was your voice, by the way. Keep it, pick another voice, or go back to the default?";

/// The first run's row, ready to draw.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct FirstRun {
    /// The parts, top to bottom.
    parts: Vec<Part>,
}

/// One part of the first run's row.
#[derive(Debug, PartialEq, Eq)]
enum Part {
    /// "Getting ready", and a bar filled to the percent, never naming what is being prepared.
    Ready(u8),
    /// The reveal's question.
    Reveal { lines: u8 },
    /// A choice's button, which sends the choice with the box as it shows.
    Choice { choice: FirstRunChoice, consent: bool },
    /// The consent box, ticked or not, and its sentence.
    Consent { ticked: bool, lines: u8 },
    /// The phrases that make the choices by voice.
    Say { words: String, lines: u8 },
}

impl Part {
    /// The part's height in device-independent pixels.
    fn height(&self) -> u32 {
        match self {
            Self::Ready(_) => LINE + GAP + BAR,
            Self::Reveal { lines } => LINE * u32::from(*lines),
            Self::Choice { .. } => CONTROL,
            Self::Consent { lines, .. } => BOX.max(SMALL_LINE * u32::from(*lines)),
            Self::Say { lines, .. } => SMALL_LINE * u32::from(*lines),
        }
    }
}

impl FirstRun {
    /// The row for `view`, or `None` when it has nothing to show, as while the demo runs.
    pub(super) fn new(view: &FirstRunView) -> Option<Self> {
        let mut parts = Vec::new();
        if let Some(pct) = view.progress_pct {
            parts.push(Part::Ready(pct.min(100)));
        }
        if view.reveal {
            parts.push(Part::Reveal { lines: lines_for(REVEAL, INNER, TEXT, 4) });
        }
        // Without "Show me something cool" no box shows, so no choice sends one that is ticked.
        let boxed = view.choices.contains(&FirstRunChoice::Surprise);
        let consent = boxed && view.consent_own_voice;
        for &choice in &view.choices {
            parts.push(Part::Choice { choice, consent });
            if choice == FirstRunChoice::Surprise {
                let lines = lines_for(CONSENT, SENTENCE_WIDTH, SMALL, 4);
                parts.push(Part::Consent { ticked: consent, lines });
            }
        }
        if let Some(choices) = say(&view.choices) {
            let empty = if boxed { format!("{choices} {TICK}") } else { choices.clone() };
            // Room for the words of an empty box, whatever its tick.
            let lines = lines_for(&empty, INNER, SMALL, 4);
            parts.push(Part::Say { words: if consent { choices } else { empty }, lines });
        }
        (!parts.is_empty()).then_some(Self { parts })
    }

    /// The row's height in device-independent pixels.
    pub(super) fn height(&self) -> u32 {
        let gaps = u32::try_from(self.parts.len().saturating_sub(1)).unwrap_or(u32::MAX);
        let parts: u32 = self.parts.iter().map(Part::height).sum();
        parts.saturating_add(GAP.saturating_mul(gaps))
    }
}

/// A choice's label on its button.
const fn label(choice: FirstRunChoice) -> &'static str {
    match choice {
        FirstRunChoice::Tour => "Take the tour",
        FirstRunChoice::Skip => "Skip",
        FirstRunChoice::Surprise => "Show me something cool",
    }
}

/// The phrase that makes a choice by voice.
const fn phrase(choice: FirstRunChoice) -> &'static str {
    match choice {
        FirstRunChoice::Tour => "take the tour",
        FirstRunChoice::Skip => "skip",
        FirstRunChoice::Surprise => "show me something cool",
    }
}

/// What to say for each choice on offer, or `None` with no choices.
fn say(choices: &[FirstRunChoice]) -> Option<String> {
    let phrases: Vec<String> =
        choices.iter().map(|choice| format!("\"{}\"", phrase(*choice))).collect();
    let (last, rest) = phrases.split_last()?;
    Some(if rest.is_empty() {
        format!("Or say {last}.")
    } else {
        format!("Or say {} or {last}.", rest.join(", "))
    })
}

/// Draws the first run's row in `row`.
pub(super) fn draw(items: &mut Vec<Item>, first_run: &FirstRun, row: Rect, ctx: Ctx<'_>) {
    let theme = ctx.theme;
    let mut column = Column { top: row.y, dips: 0, ctx };
    for (part, place) in first_run.parts.iter().zip(0_u32..) {
        if place > 0 {
            column.next(GAP);
        }
        let rect = Rect { x: row.x, w: row.w, ..column.next(part.height()) };
        match part {
            Part::Ready(pct) => {
                let line = ctx.px(LINE).min(rect.h);
                let head = Rect { h: line, ..rect };
                items.push(bold(head, "Getting ready".to_owned(), ctx.px(TEXT), theme.text));
                let bar_h = ctx.px(BAR).max(1).min(rect.h);
                let track = Rect { y: offset(rect.y, rect.h - bar_h), h: bar_h, ..rect };
                let filled = Rect { w: portion(track.w, *pct), ..track };
                items.push(Item::Fill { rect: track, radius: bar_h / 2, colour: theme.track });
                items.push(Item::Fill { rect: filled, radius: bar_h / 2, colour: theme.accent });
            }
            Part::Reveal { lines } => {
                items.push(text(rect, REVEAL.to_owned(), ctx.px(TEXT), theme.text, *lines));
            }
            Part::Choice { choice, consent } => {
                let input = HudInput::FirstRun { choice: *choice, consent_own_voice: *consent };
                let colours = match choice {
                    FirstRunChoice::Surprise => (theme.accent, theme.on_accent),
                    FirstRunChoice::Tour | FirstRunChoice::Skip => (theme.track, theme.text),
                };
                button(items, rect, label(*choice), colours, input, ctx);
            }
            Part::Consent { ticked, lines } => consent(items, *ticked, *lines, rect, ctx),
            Part::Say { words, lines } => {
                items.push(text(rect, words.clone(), ctx.px(SMALL), theme.dim, *lines));
            }
        }
    }
}

/// The consent box at the left of `rect`, centred down the part as the renderer centres the
/// sentence in its box, and the sentence beside it. A click anywhere on the part, as on a box's
/// label, asks for the other value.
fn consent(items: &mut Vec<Item>, ticked: bool, lines: u8, rect: Rect, ctx: Ctx<'_>) {
    let theme = ctx.theme;
    let side = ctx.px(BOX).min(rect.h).min(rect.w);
    let square = Rect { x: rect.x, ..centred(rect, side) };
    let radius = ctx.px(BAR);
    if ticked {
        items.push(Item::Fill { rect: square, radius, colour: theme.accent });
        let tick = centred(square, side.saturating_sub(ctx.px(BAR)));
        items.push(Item::Icon { rect: tick, icon: Icon::Tick, colour: theme.on_accent });
    } else {
        let width = ctx.line_width();
        items.push(Item::Stroke { rect: square, radius, width, colour: theme.text });
    }
    let x = offset(rect.x, side.saturating_add(ctx.px(GAP)).min(rect.w));
    let sentence = Rect { x, w: span(x, right(&rect)), ..rect };
    items.push(text(sentence, CONSENT.to_owned(), ctx.px(SMALL), theme.text, lines));
    items.push(Item::Hit { rect, input: HudInput::ConsentOwnVoice { ticked: !ticked } });
}
