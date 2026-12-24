//! The panels that ask for a pick or an approval: a confirm question with its options and an
//! optional image, a contact sheet, a drafted skill held for review, a route proposal and the
//! voice picker. A click sends the panel's own id with the option (`Answer`) or the skill and
//! line (`ApproveSkillLine`, `ApproveDraft`). A route proposal and the voice picker carry no id a
//! click could send, so they say what to say instead. Untrusted text (a draft, a server's name,
//! a worker's note) is shown through `shown`, and no control comes from it.

use eileen_contracts::hud::{ContactItem, HudInput};
use eileen_contracts::ids::SkillId;
use eileen_contracts::record::BlobRef;

use super::{Block, Button, Cell, Ctx, FINE, Panel, READ, Tone, Words, shown};

/// The most images on a contact sheet (BUILD.md section 2.7: up to nine thumbnails).
const MAX_CONTACTS: usize = 9;
/// The most lines of a drafted skill the panel shows.
const MAX_DRAFT_LINES: usize = 200;
/// The most rows one line of a draft takes. A longer line cannot be shown whole, so nothing that
/// includes it can be approved from the panel.
const MAX_LINE_ROWS: u8 = 12;
/// The most characters of one draft line read for the panel: with its number, more than a
/// [`Words`] reads, so a line that was not read to its end never counts as shown whole.
const LINE_CHARS: usize = READ;
/// The most characters of a label or a registry field read for the panel.
const FIELD_CHARS: usize = 500;
/// "Approve line <n>"'s width.
const APPROVE_WIDTH: u32 = 128;

/// A question with its options as buttons, under its image when it has one. A click sends
/// `Answer` with the question's id and the option's place, from 0, so at most 256 options
/// show. The options are one block: a short work area shows all of them or none.
pub(super) fn confirm(
    image: Option<&BlobRef>,
    question: &str,
    options: &[String],
    id: u64,
    ctx: Ctx<'_>,
) -> Panel {
    let mut blocks = Vec::new();
    if let Some(image) = image {
        blocks.push(Block::Image(image.clone()));
    }
    blocks.push(Block::body(question, 4, ctx));
    let choices = options.iter().zip(0..=u8::MAX).map(|(label, option)| {
        let input = HudInput::Answer { id, option };
        Button { label: label.clone(), input, width: 0 }
    });
    blocks.push(Block::Choices(choices.collect()));
    Panel { title: "Question".to_owned(), blocks }
}

/// Up to nine images in rows of three, each numbered with its label. A click on one sends
/// `Answer` with the sheet's id and the image's place, from 0. The images are one block, so a
/// short work area shows all of them or none.
pub(super) fn contact_sheet(items: &[ContactItem], id: u64, ctx: Ctx<'_>) -> Panel {
    let cells = items
        .iter()
        .take(MAX_CONTACTS)
        .zip(0..=u8::MAX)
        .map(|(item, option)| Cell {
            image: item.image.clone(),
            label: format!("{}. {}", u16::from(option) + 1, shown(&item.label, FIELD_CHARS)),
            input: HudInput::Answer { id, option },
        })
        .collect();
    let hint = Block::line("Click the one you mean.", Tone::Dim, 1, ctx);
    let blocks = vec![Block::Cells(cells), hint];
    Panel { title: "Which one?".to_owned(), blocks }
}

/// A drafted skill held for review, one block per line with its number, counted from 1 over
/// `str::lines` as `ApproveSkillLine` counts. A draft held line by line shows each held line in
/// the warning colour with "Approve line <n>" under it. A draft held whole shows "Approve the
/// draft" after its last line, so the button shows only when every line does: never past 200
/// lines, never when one line is longer than [`MAX_LINE_ROWS`] rows, and never when the work
/// area cuts the panel. An empty `held` means the draft is held whole.
pub(super) fn draft_review(skill: &SkillId, draft: &str, held: &[u32], ctx: Ctx<'_>) -> Panel {
    let whole = held.is_empty();
    let wanted = if whole {
        "Read the whole draft before approving it."
    } else {
        "Some lines wait for your approval."
    };
    let mut blocks = vec![Block::line(wanted, Tone::Dim, 2, ctx)];
    let mut too_long = None;
    let mut lines = draft.lines().zip(1_u32..);
    for (line, number) in lines.by_ref().take(MAX_DRAFT_LINES) {
        let is_held = held.contains(&number);
        let tone = match (is_held, whole) {
            (true, _) => Tone::Warn,
            (false, true) => Tone::Plain,
            (false, false) => Tone::Dim,
        };
        let content = format!("{number}  {}", shown(line, LINE_CHARS));
        let words = Words::new(&content, ctx.inner(), FINE, MAX_LINE_ROWS, ctx);
        let fits = words.fits();
        blocks.push(Block::Text { words, tone });
        if !fits {
            too_long.get_or_insert(number);
        }
        if is_held {
            blocks.push(if fits {
                let input = HudInput::ApproveSkillLine { skill: skill.clone(), line: number };
                let label = format!("Approve line {number}");
                Block::Button(Button { label, input, width: APPROVE_WIDTH })
            } else {
                let why = format!(
                    "Line {number} is too long to show whole, so it cannot be approved here."
                );
                Block::line(&why, Tone::Warn, 2, ctx)
            });
        }
    }
    if lines.next().is_some() {
        blocks.push(Block::line("The rest was cut.", Tone::Dim, 1, ctx));
    } else if whole {
        blocks.push(match too_long {
            None => {
                let input = HudInput::ApproveDraft { skill: skill.clone() };
                Block::Button(Button { label: "Approve the draft".to_owned(), input, width: 0 })
            }
            Some(number) => {
                let why = format!(
                    "Line {number} is too long to show whole, so the draft cannot be approved here."
                );
                Block::line(&why, Tone::Warn, 2, ctx)
            }
        });
    }
    Panel { title: "Review a drafted skill".to_owned(), blocks }
}

/// A route proposal's registry fields.
pub(super) struct Route<'a> {
    pub(super) app: &'a str,
    pub(super) server: &'a str,
    pub(super) publisher: Option<&'a str>,
    pub(super) from_app_vendor: bool,
    pub(super) verified: bool,
    pub(super) package: Option<&'a str>,
    pub(super) source_url: &'a str,
    pub(super) note: &'a str,
}

/// A route proposal, from its registry fields, with Claude's note fenced off below them.
/// Accepting it is a Safety settings change that needs its own approval, so the panel only
/// says how to start it by voice. A publisher that is not the app's maker is said so, in the
/// warning colour (BUILD.md section 6, WP5: the squatter entry).
pub(super) fn route_proposal(route: &Route<'_>, ctx: Ctx<'_>) -> Panel {
    let publisher = match (route.publisher, route.from_app_vendor) {
        (Some(name), true) => (format!("Published by {name}, the app's maker"), Tone::Plain),
        (Some(name), false) => (format!("Published by {name}, not by the app's maker"), Tone::Warn),
        (None, _) => ("The publisher is not verified".to_owned(), Tone::Warn),
    };
    let verified = if route.verified {
        ("Matched to a registry entry", Tone::Plain)
    } else {
        ("Not matched to a registry entry", Tone::Warn)
    };
    let package = route.package.map_or_else(
        || "No package".to_owned(),
        |name| format!("Package {}", shown(name, FIELD_CHARS)),
    );
    let source = format!("Source: {}", shown(route.source_url, FIELD_CHARS));
    let blocks = vec![
        Block::entry(shown(route.server, FIELD_CHARS), &package, Tone::Plain, None, ctx),
        Block::line(&publisher.0, publisher.1, 2, ctx),
        Block::line(verified.0, verified.1, 1, ctx),
        Block::line(&source, Tone::Plain, 2, ctx),
        Block::Heading("Claude's note, not checked".to_owned()),
        Block::line(&shown(route.note, FIELD_CHARS), Tone::Dim, 6, ctx),
        Block::line("Say \"add that server\" to start adding it.", Tone::Plain, 2, ctx),
    ];
    Panel { title: format!("A server for {}", route.app), blocks }
}

/// The voices to pick from, each with the phrase that picks it.
pub(super) fn voice_picker(voices: &[String], ctx: Ctx<'_>) -> Panel {
    let voice = |voice: &String| {
        let say = format!("Say \"use {voice}\"");
        Block::entry(voice.clone(), &say, Tone::Plain, None, ctx)
    };
    let blocks = voices.iter().map(voice).collect();
    Panel { title: "Pick a voice".to_owned(), blocks }
}
