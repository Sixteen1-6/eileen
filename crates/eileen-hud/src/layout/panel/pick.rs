//! The panels that ask for a pick or an approval: a confirm question with its options and an
//! optional image, a contact sheet, a drafted skill held for review, a route proposal and the
//! voice picker. A click sends the panel's own id with the option (`Answer`), the skill and line
//! (`ApproveSkillLine`, `ApproveDraft`) or the proposal (`AcceptRoute`); a route proposal and the
//! voice picker also say what to say instead. Someone else's text (a draft, a server's name, a
//! worker's note) goes through `sanitize` and sits beside a label, a number or a bar of Eileen's,
//! so no line of it can pass for one of hers, and no control comes from it.
//!
//! Where a click agrees to a text on an earlier page than its button, the user has turned that page
//! themselves ([`crate::pages`]).

use eileen_contracts::hud::{ContactItem, HudInput, RoutePanel};
use eileen_contracts::ids::SkillId;
use eileen_contracts::learn::RouteKind;
use eileen_contracts::record::BlobRef;

use super::{
    BODY, Block, Button, CELLS, Cell, Ctx, FINE, IMAGE, Label, NUMBER, ON_PAGES, Panel,
    START_LINES, Shows, Tone, WHOLE_LINES, Words, shown,
};

/// The most images on a contact sheet (BUILD.md section 2.7: up to nine thumbnails).
const MAX_CONTACTS: usize = 9;
/// The most lines of a drafted skill the panel shows.
const MAX_DRAFT_LINES: usize = 1_000;
/// The width of the column that holds the name of a route proposal's field.
const FIELD: u32 = 76;
/// The most characters read of the caption of an image to pick, which has one line.
const CAPTION_CHARS: usize = 500;
/// "Approve line <n>"'s width.
const APPROVE_WIDTH: u32 = 128;
/// Accept's width on a route proposal.
const ACCEPT_WIDTH: u32 = 96;
/// How to pick from a numbered list, on one line.
const PICK_HINT: &str = "Click one, or say \"the second one\".";

/// The row `number` of a list to pick from as text, for one that has no button.
fn listed(label: &str, number: u32, tone: Tone, ctx: Ctx<'_>) -> Block {
    let beside = ctx.inner().saturating_sub(ctx.px(NUMBER));
    Block::numbered(number, Words::quoted(label, beside, FINE, ON_PAGES, ctx), tone)
}

/// A question with its options as numbered buttons, under its image when it has one, so nobody has
/// to count to say "the second one". A click sends `Answer` with the question's id and the option's
/// place, from 0. The buttons show only when the user sees all of what they choose between: the
/// question and every option, at most the 256 that an answer can name. Without them a line says
/// why, the options are listed beside their numbers, and the user answers by voice.
pub(super) fn confirm(
    image: Option<&BlobRef>,
    question: &str,
    options: &[String],
    id: u64,
    ctx: Ctx<'_>,
) -> Panel {
    let picture = |image: &BlobRef| Block::Image { blob: image.clone(), height: IMAGE };
    let mut blocks: Vec<_> = image.map(picture).into_iter().collect();
    let asked = Words::agreed(question, ctx.inner(), BODY, ON_PAGES, ctx);
    let label =
        |(option, place): (&String, u8)| (place, Button::label(option, NUMBER, WHOLE_LINES, ctx));
    let labels: Vec<_> = options.iter().zip(0..=u8::MAX).map(label).collect();
    let mut unseen = asked.shows().why_not("The question").or_else(|| {
        let mut labels = labels.iter();
        labels.find_map(|(at, label)| label.shows().why_not(&format!("Answer {}", number(*at))))
    });
    if labels.len() < options.len() {
        unseen = unseen.or_else(|| Some("There are too many answers to click on one".to_owned()));
    }
    blocks.push(Block::Text { words: asked, tone: Tone::Plain });
    if let Some(why) = unseen {
        blocks.extend(by_voice(&why, options.iter().map(String::as_str), ctx));
    } else {
        let answer = |(option, label)| {
            Button::theirs(Some(number(option)), label, HudInput::Answer { id, option })
        };
        blocks.push(Block::Choices(labels.into_iter().map(answer).collect()));
    }
    Panel::new("Question", blocks)
}

/// A question's answers where no page has room for all of their buttons.
pub(super) fn without_room(answers: &[Button], ctx: Ctx<'_>) -> Vec<Block> {
    let options = answers.iter().filter_map(|answer| match &answer.label {
        Label::Theirs { words, .. } => Some(words.content()),
        Label::Own(_) => None,
    });
    by_voice("There is no room for all of the answers at once", options, ctx)
}

/// A question's answers without buttons: `why` there are none, then each beside its number.
fn by_voice<'a>(why: &str, options: impl Iterator<Item = &'a str>, ctx: Ctx<'_>) -> Vec<Block> {
    let mut blocks = vec![Block::line(&format!("{why}, so answer by voice."), Tone::Warn, ctx)];
    blocks.extend(options.zip(1..).map(|(option, at)| listed(option, at, Tone::Plain, ctx)));
    blocks
}

/// The number of a row to pick from, counted from 1.
fn number(option: u8) -> u32 {
    u32::from(option) + 1
}

/// Up to nine images in rows of three, each numbered with its label, under a line that says how to
/// pick one. A click on one sends `Answer` with the sheet's id and the image's place, from 0. The
/// user picks by the image, so its label is a caption on one line, cut when it is longer.
pub(super) fn contact_sheet(items: &[ContactItem], id: u64, ctx: Ctx<'_>) -> Panel {
    let cell = |(item, option): (&ContactItem, u8)| Cell {
        image: item.image.clone(),
        label: format!("{}. {}", number(option), shown(&item.label, CAPTION_CHARS)),
        input: HudInput::Answer { id, option },
    };
    let mut cells = items.iter().take(MAX_CONTACTS).zip(0..=u8::MAX).map(cell).peekable();
    let mut blocks = vec![Block::line(PICK_HINT, Tone::Dim, ctx)];
    while cells.peek().is_some() {
        blocks.push(Block::Cells(cells.by_ref().take(CELLS as usize).collect()));
    }
    Panel::new("Which one?", blocks)
}

/// A drafted skill held for review, one block per line beside its number, counted from 1 over
/// `str::lines` as `ApproveSkillLine` counts. A draft held line by line shows each held line in
/// the warning colour with "Approve line <n>" under it. A draft held whole shows "Approve the
/// draft" after its last line, so nobody gets to the button but past every line, and there is none
/// when the draft has more than [`MAX_DRAFT_LINES`]. Neither shows for a text with hidden
/// characters, or with nothing in it, though a draft may have empty lines. An empty `held` means
/// the draft is held whole.
pub(super) fn draft_review(skill: &SkillId, draft: &str, held: &[u32], ctx: Ctx<'_>) -> Panel {
    let whole = held.is_empty();
    let wanted = if whole {
        "Read the whole draft before approving it."
    } else {
        "Some lines wait for your approval."
    };
    let mut blocks = vec![Block::line(wanted, Tone::Dim, ctx)];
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
        let words = Words::agreed(line, beside, FINE, ON_PAGES, ctx);
        let shows = words.shows();
        let why = shows.why_not(&format!("Line {number}"));
        blocks.push(Block::numbered(number, words, tone));
        if is_held {
            blocks.push(match why {
                None => {
                    let input = HudInput::ApproveSkillLine { skill: skill.clone(), line: number };
                    let label = format!("Approve line {number}");
                    Block::Button(Button::own(label, input, APPROVE_WIDTH))
                }
                Some(why) => {
                    let why = format!("{why}, so it cannot be approved here.");
                    Block::line(&why, Tone::Warn, ctx)
                }
            });
        } else if shows != Shows::Blank {
            says = true;
            unseen = unseen.or(why);
        }
    }
    if lines.next().is_some() {
        blocks.push(Block::line("The rest was cut.", Tone::Dim, ctx));
    } else if whole {
        let nothing = (!says).then(|| "The draft says nothing".to_owned());
        blocks.push(match unseen.or(nothing) {
            None => {
                let input = HudInput::ApproveDraft { skill: skill.clone() };
                Block::Button(Button::own("Approve the draft", input, 0))
            }
            Some(why) => {
                let why = format!("{why}, so the draft cannot be approved here.");
                Block::line(&why, Tone::Warn, ctx)
            }
        });
    }
    Panel::new("Review a drafted skill", blocks)
}

/// A route proposal: who vouches for it, what it is, and how to accept it ("add that server", or
/// Accept, which sends `AcceptRoute`) with what that does. Claude's note comes last, so it is never
/// what stands before the decision. What Eileen says about the route takes the whole width, and
/// each field has its name beside it, so no field can pass for such a line. A registry entry says
/// who published it, in the warning colour when that is not the app's maker (BUILD.md section 6,
/// WP5: the squatter entry). Nothing without a registry entry names a publisher, because nobody
/// checked it. Accept comes after every field, because a click on it takes the proposal as it
/// stands. A line says why where there is none (`not_accepted`).
pub(super) fn route_proposal(route: &RoutePanel, ctx: Ctx<'_>) -> Panel {
    let (title, then) = match route.kind {
        RouteKind::AppMcp => ("A server to add", "Adding it then needs your approval."),
        RouteKind::AppApi => {
            ("A link to keep", "Eileen then keeps the link, and Claude's later jobs use it.")
        }
        RouteKind::DeepLink => ("Links to allow", "Allowing them then needs your approval."),
    };
    let beside = ctx.inner().saturating_sub(ctx.px(FIELD));
    let field = |name, said: &str| (name, Words::agreed(said, beside, FINE, ON_PAGES, ctx));
    let mut fields = vec![field("Name", route.server.get()), field("App", &route.app)];
    let says = |tone| move |line: &str| Block::line(line, tone, ctx);
    let (plain, warns) = (says(Tone::Plain), says(Tone::Warn));
    let mut blocks = Vec::new();
    if route.verified {
        let publisher = route.publisher.as_deref().map(|name| field("Publisher", name));
        let publisher = publisher.filter(|(_, words)| words.shows() != Shows::Blank);
        blocks.push(match (&publisher, route.from_app_vendor) {
            (Some(_), true) => plain("Published by the app's maker"),
            (Some(_), false) => warns("Not published by the app's maker"),
            (None, _) => warns("The publisher is not verified"),
        });
        blocks.push(plain("Matched to a registry entry"));
        fields.extend(publisher);
    } else {
        blocks.push(warns("Unverified: suggested by Claude"));
    }
    if let Some(package) = &route.package {
        fields.push(field("Package", package.get()));
    } else if route.kind != RouteKind::AppMcp {
        blocks.push(plain("Nothing to install"));
    }
    // Accepting a guide keeps its link and nothing else, so one without a link has no Accept.
    let source = field("Source", route.source_url.get());
    if source.1.shows() != Shows::Blank || route.kind == RouteKind::AppApi {
        fields.push(source);
    } else if route.kind == RouteKind::AppMcp {
        blocks.push(warns("No source link"));
    }
    let refused = not_accepted(route, &fields);
    blocks.extend(fields.into_iter().map(|(name, words)| Block::Field {
        label: name.to_owned(),
        column: FIELD,
        words,
        tone: Tone::Plain,
    }));
    if let Some(why) = refused {
        blocks.push(warns(&format!("{why}, so it cannot be accepted here.")));
    } else {
        blocks.push(plain(&format!("Say \"add that server\" or click Accept. {then}")));
        let accept = HudInput::AcceptRoute { proposal: route.proposal };
        blocks.push(Block::Button(Button::own("Accept", accept, ACCEPT_WIDTH)));
    }
    blocks.push(Block::heading("Claude's note, not checked", ctx));
    blocks.push(Block::quote(route.note.get(), FINE, Tone::Dim, ctx));
    Panel::new(title, blocks)
}

/// Why a route has no Accept: the user does not see all of one of its `fields`, there is nothing
/// that Eileen could install, or its source reads as another site than the one it opens.
fn not_accepted(route: &RoutePanel, fields: &[(&str, Words)]) -> Option<String> {
    let unseen = fields
        .iter()
        .find_map(|(name, words)| words.shows().why_not(&format!("The {}", name.to_lowercase())));
    unseen.or_else(|| {
        let why = if route.kind == RouteKind::AppMcp && route.package.is_none() {
            "It has no package that Eileen can install"
        } else if reads_as_another_site(route.source_url.get()) {
            "The source does not open the site it starts with"
        } else {
            return None;
        };
        Some(why.to_owned())
    })
}

/// Whether a link has a user name before its site, which reads as the site: a browser opens
/// `other.example` for `https://example.com@other.example`. So is a link with a tab or a line
/// break: a browser drops them before it reads a link (the URL standard's basic parser), and
/// `https://example.com<line break>.other.example` opens `example.com.other.example`.
fn reads_as_another_site(link: &str) -> bool {
    if link.contains(['\t', '\n', '\r']) {
        return true;
    }
    let after = link.split_once(':').map_or(link, |(_, after)| after);
    let site = after.trim_start_matches(['/', '\\']).split(['/', '?', '#']).next();
    site.is_some_and(|site| site.contains('@'))
}

/// The voices to pick from as numbered buttons, under a line that says how to pick one. A click
/// sends `Answer` with the picker's id and the voice's place, from 0, so at most 256 voices show.
/// Each voice is a block of its own, unlike a question's answers, so they can go on from page to
/// page. A voice whose name does not show whole is a line without a button.
pub(super) fn voice_picker(voices: &[String], id: u64, ctx: Ctx<'_>) -> Panel {
    let mut blocks = vec![Block::line(PICK_HINT, Tone::Dim, ctx)];
    blocks.extend(voices.iter().zip(0..=u8::MAX).map(|(voice, option)| {
        let (label, number) = (Button::label(voice, NUMBER, START_LINES, ctx), number(option));
        if label.shows() == Shows::Whole {
            Block::Button(Button::theirs(Some(number), label, HudInput::Answer { id, option }))
        } else {
            listed(voice, number, Tone::Dim, ctx)
        }
    }));
    Panel::new("Pick a voice", blocks)
}
