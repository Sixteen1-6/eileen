//! The panels that ask for a pick or an approval: a confirm question with its options and an
//! optional image, a contact sheet, a drafted skill held for review, a route proposal and the
//! voice picker. A click sends the panel's own id with the option (`Answer`) or the skill and
//! line (`ApproveSkillLine`, `ApproveDraft`). A route proposal and the voice picker carry no id a
//! click could send, so they say what to say instead. Untrusted text (a draft, a server's name,
//! a worker's note) is shown through `shown`, and no control comes from it.

use eileen_contracts::hud::{ContactItem, HudInput};
use eileen_contracts::ids::SkillId;
use eileen_contracts::record::BlobRef;

use super::{
    BODY, Block, Button, Cell, Ctx, FINE, GAP, IMAGE, LEAST_IMAGE, NO_ROOM, Panel, START_LINES,
    Shows, Tone, WHOLE_LINES, Words, shown,
};

/// The most images on a contact sheet (BUILD.md section 2.7: up to nine thumbnails).
const MAX_CONTACTS: usize = 9;
/// The most lines of a drafted skill the panel shows.
const MAX_DRAFT_LINES: usize = 200;
/// The width of the column that holds the number of a draft's line or of an answer.
const NUMBER: u32 = 32;
/// The most characters of a label or a registry field read for the panel.
const FIELD_CHARS: usize = 500;
/// "Approve line <n>"'s width.
const APPROVE_WIDTH: u32 = 128;

/// A question with its options as buttons, under its image when it has one. A click sends
/// `Answer` with the question's id and the option's place, from 0. The buttons show only when
/// `room` holds everything the user chooses between and they see all of it: the image, the question
/// and every option, at most the 256 that an answer can name. Without them a line says why, the
/// options are listed beside their numbers, and the user answers by voice.
pub(super) fn confirm(
    image: Option<&BlobRef>,
    question: &str,
    options: &[String],
    id: u64,
    room: u32,
    ctx: Ctx<'_>,
) -> Panel {
    let asked = Words::agreed(question, ctx.inner(), BODY, WHOLE_LINES, ctx);
    let text = |words: Words| Block::Text { words, tone: Tone::Plain };
    let named = options.iter().zip(0..=u8::MAX);
    let label = |(option, place): (&String, u8)| (place, Button::label(option, ctx));
    let labels: Vec<_> = named.clone().map(label).collect();
    let unseen = asked.shows().why_not("The question").or_else(|| {
        let mut labels = labels.iter();
        labels.find_map(|(at, label)| label.shows().why_not(&format!("Answer {}", number(*at))))
    });
    let panel = |blocks: Vec<Block>| Panel { title: "Question".to_owned(), blocks };
    if unseen.is_none() && labels.len() == options.len() {
        let answer = |(option, label)| Button::theirs(label, HudInput::Answer { id, option });
        let answers = labels.into_iter().map(answer).collect();
        let mut whole = panel(vec![text(asked.clone()), Block::Choices(answers)]);
        match image.map(|image| picture(image, &whole, room)) {
            None if whole.height() <= room => return whole,
            Some(Some(picture)) => {
                whole.blocks.insert(0, picture);
                return whole;
            }
            None | Some(None) => {}
        }
    }
    let why = unseen.unwrap_or_else(|| NO_ROOM.to_owned());
    let why = Block::line(&format!("{why}, so answer by voice."), Tone::Warn, 3, ctx);
    let mut blocks = vec![text(asked.start(START_LINES)), why];
    let beside = ctx.inner().saturating_sub(ctx.px(NUMBER));
    blocks.extend(named.map(|(option, place)| {
        let words = Words::new(&shown(option, FIELD_CHARS), beside, FINE, 2, ctx);
        Block::Field { label: number(place).to_string(), column: NUMBER, words, tone: Tone::Plain }
    }));
    let mut listed = panel(blocks);
    if let Some(image) = image {
        let gone = || Block::line("The picture does not fit here.", Tone::Warn, 1, ctx);
        let top = picture(image, &listed, room).unwrap_or_else(gone);
        listed.blocks.insert(0, top);
    }
    listed
}

/// The number of a row to pick from, counted from 1.
fn number(option: u8) -> u32 {
    u32::from(option) + 1
}

/// A question's image over the rest of its panel, as high as `room` allows, or `None` when that is
/// too low to see what it shows.
fn picture(image: &BlobRef, rest: &Panel, room: u32) -> Option<Block> {
    let height = room.saturating_sub(rest.height().saturating_add(GAP)).min(IMAGE);
    (height >= LEAST_IMAGE).then(|| Block::Image { blob: image.clone(), height })
}

/// Up to nine images in rows of three, each numbered with its label. A click on one sends
/// `Answer` with the sheet's id and the image's place, from 0. The images are one block, so a
/// short work area shows all of them or none. The user picks by the image, so its label is a
/// caption on one line, cut when it is longer.
pub(super) fn contact_sheet(items: &[ContactItem], id: u64, ctx: Ctx<'_>) -> Panel {
    let cells = items
        .iter()
        .take(MAX_CONTACTS)
        .zip(0..=u8::MAX)
        .map(|(item, option)| Cell {
            image: item.image.clone(),
            label: format!("{}. {}", number(option), shown(&item.label, FIELD_CHARS)),
            input: HudInput::Answer { id, option },
        })
        .collect();
    let hint = Block::line("Click the one you mean.", Tone::Dim, 1, ctx);
    let blocks = vec![Block::Cells(cells), hint];
    Panel { title: "Which one?".to_owned(), blocks }
}

/// A drafted skill held for review, one block per line beside its number, counted from 1 over
/// `str::lines` as `ApproveSkillLine` counts. A draft held line by line shows each held line in
/// the warning colour with "Approve line <n>" under it. A draft held whole shows "Approve the
/// draft" after its last line, so the button shows only when every line does: never past 200
/// lines, never when one line is longer than [`WHOLE_LINES`] rows, and never when the work
/// area cuts the panel. Neither shows for a text with hidden characters, or with nothing in it,
/// though a draft may have empty lines. An empty `held` means the draft is held whole.
pub(super) fn draft_review(skill: &SkillId, draft: &str, held: &[u32], ctx: Ctx<'_>) -> Panel {
    let whole = held.is_empty();
    let wanted = if whole {
        "Read the whole draft before approving it."
    } else {
        "Some lines wait for your approval."
    };
    let mut blocks = vec![Block::line(wanted, Tone::Dim, 2, ctx)];
    let beside = ctx.inner().saturating_sub(ctx.px(NUMBER));
    let (mut unseen, mut says) = (None, false);
    let mut lines = draft.lines().zip(1_u32..);
    for (line, number) in lines.by_ref().take(MAX_DRAFT_LINES) {
        let is_held = held.contains(&number);
        let tone = match (is_held, whole) {
            (true, _) => Tone::Warn,
            (false, true) => Tone::Plain,
            (false, false) => Tone::Dim,
        };
        let words = Words::agreed(line, beside, FINE, WHOLE_LINES, ctx);
        let shows = words.shows();
        let why = shows.why_not(&format!("Line {number}"));
        blocks.push(Block::Field { label: number.to_string(), column: NUMBER, words, tone });
        if is_held {
            blocks.push(match why {
                None => {
                    let input = HudInput::ApproveSkillLine { skill: skill.clone(), line: number };
                    let label = format!("Approve line {number}");
                    Block::Button(Button::own(label, input, APPROVE_WIDTH))
                }
                Some(why) => {
                    let why = format!("{why}, so it cannot be approved here.");
                    Block::line(&why, Tone::Warn, 3, ctx)
                }
            });
        } else if shows != Shows::Blank {
            says = true;
            unseen = unseen.or(why);
        }
    }
    if lines.next().is_some() {
        blocks.push(Block::line("The rest was cut.", Tone::Dim, 1, ctx));
    } else if whole {
        let nothing = (!says).then(|| "The draft says nothing".to_owned());
        blocks.push(match unseen.or(nothing) {
            None => {
                let input = HudInput::ApproveDraft { skill: skill.clone() };
                Block::Button(Button::own("Approve the draft", input, 0))
            }
            Some(why) => {
                let why = format!("{why}, so the draft cannot be approved here.");
                Block::line(&why, Tone::Warn, 3, ctx)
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
