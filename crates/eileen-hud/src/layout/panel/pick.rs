//! The panels that ask for a pick or an approval: a confirm question with its options and an
//! optional image, a contact sheet, a drafted skill held for review, a route proposal and the
//! voice picker. A click sends the panel's own id with the option (`Answer`), the skill and line
//! (`ApproveSkillLine`, `ApproveDraft`) or the proposal (`AcceptRoute`); a route proposal and the
//! voice picker also say what to say instead. Someone else's text (a draft, a server's name, a
//! worker's note) goes through `sanitize` and sits beside a label, a number or a bar of Eileen's,
//! so no line of it can pass for one of hers, and no control comes from it.

use eileen_contracts::hud::{ContactItem, HudInput, RoutePanel};
use eileen_contracts::ids::SkillId;
use eileen_contracts::learn::RouteKind;
use eileen_contracts::record::BlobRef;

use super::{
    BODY, Block, Button, Cell, Ctx, FINE, GAP, IMAGE, LEAST_IMAGE, NO_ROOM, NUMBER, Panel,
    START_LINES, Shows, Tone, WHOLE_LINES, Words, shown,
};

/// The most images on a contact sheet (BUILD.md section 2.7: up to nine thumbnails).
const MAX_CONTACTS: usize = 9;
/// The most lines of a drafted skill the panel shows.
const MAX_DRAFT_LINES: usize = 200;
/// The width of the column that holds the name of a route proposal's field.
const FIELD: u32 = 76;
/// The most characters of a label or a registry field read for the panel.
const FIELD_CHARS: usize = 500;
/// "Approve line <n>"'s width.
const APPROVE_WIDTH: u32 = 128;
/// Accept's width on a route proposal.
const ACCEPT_WIDTH: u32 = 96;
/// How to pick from a numbered list, on one line.
const PICK_HINT: &str = "Click one, or say \"the second one\".";

/// The row `number` of a list to pick from as text, for one that has no button.
fn listed(label: &str, number: u32, tone: Tone, ctx: Ctx<'_>) -> Block {
    let beside = ctx.inner().saturating_sub(ctx.px(NUMBER));
    let words = Words::new(&shown(label, FIELD_CHARS), beside, FINE, 2, ctx);
    Block::numbered(number, words, tone)
}

/// A question with its options as numbered buttons, under its image when it has one, so nobody has
/// to count to say "the second one". A click sends `Answer` with the question's id and the option's
/// place, from 0. The buttons show only when `room` holds everything the user chooses between and
/// they see all of it: the image, the question and every option, at most the 256 that an answer can
/// name. Without them a line says why, the options are listed beside their numbers, and the user
/// answers by voice.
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
    let label = |(option, place): (&String, u8)| (place, Button::label(option, NUMBER, ctx));
    let labels: Vec<_> = named.clone().map(label).collect();
    let unseen = asked.shows().why_not("The question").or_else(|| {
        let mut labels = labels.iter();
        labels.find_map(|(at, label)| label.shows().why_not(&format!("Answer {}", number(*at))))
    });
    let panel = |blocks: Vec<Block>| Panel { title: "Question".to_owned(), blocks };
    if unseen.is_none() && labels.len() == options.len() {
        let answer = |(option, label)| {
            Button::theirs(Some(number(option)), label, HudInput::Answer { id, option })
        };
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
    blocks.extend(named.map(|(option, place)| listed(option, number(place), Tone::Plain, ctx)));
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
    let blocks = vec![Block::Cells(cells), Block::line(PICK_HINT, Tone::Dim, 1, ctx)];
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

/// A route proposal: who vouches for it, what it is, and how to accept it ("add that server", or
/// Accept, which sends `AcceptRoute`) with what that does. Claude's note comes last, so a short work
/// area cuts it before the decision. What Eileen says about the route takes the whole width, and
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
    let field = |name, said: &str| (name, Words::agreed(said, beside, FINE, WHOLE_LINES, ctx));
    let mut fields = vec![field("Name", route.server.get()), field("App", &route.app)];
    let says = |tone| move |line: &str| Block::line(line, tone, 3, ctx);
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
    let cut = fields.iter().any(|(_, words)| words.shows() != Shows::Whole);
    let refused = not_accepted(route, &fields);
    blocks.extend(fields.into_iter().map(|(name, words)| {
        let words = if cut { words.start(START_LINES) } else { words };
        Block::Field { label: name.to_owned(), column: FIELD, words, tone: Tone::Plain }
    }));
    blocks.push(match refused {
        None => {
            let say = format!("Say \"add that server\" or click Accept. {then}");
            let accept = HudInput::AcceptRoute { proposal: route.proposal };
            Block::Ask {
                say: Words::new(&say, ctx.inner(), FINE, 6, ctx),
                button: Button::own("Accept", accept, ACCEPT_WIDTH),
            }
        }
        Some(why) => warns(&format!("{why}, so it cannot be accepted here.")),
    });
    blocks.push(Block::Heading("Claude's note, not checked".to_owned()));
    blocks.push(Block::quote(route.note.get(), FINE, Tone::Dim, 6, ctx));
    Panel { title: title.to_owned(), blocks }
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
/// `other.example` for `https://example.com@other.example`.
fn reads_as_another_site(link: &str) -> bool {
    let after = link.split_once(':').map_or(link, |(_, after)| after);
    let site = after.trim_start_matches(['/', '\\']).split(['/', '?', '#']).next();
    site.is_some_and(|site| site.contains('@'))
}

/// The voices to pick from as numbered buttons, under a line that says how to pick one. A click
/// sends `Answer` with the picker's id and the voice's place, from 0, so at most 256 voices show.
/// Each voice is a block of its own, unlike a question's answers, so a short work area shows the
/// first voices that fit, in order, and counts the rest. A voice whose name does not show whole is a
/// line without a button.
pub(super) fn voice_picker(voices: &[String], id: u64, ctx: Ctx<'_>) -> Panel {
    let mut blocks = vec![Block::line(PICK_HINT, Tone::Dim, 1, ctx)];
    blocks.extend(voices.iter().zip(0..=u8::MAX).map(|(voice, option)| {
        let (label, number) = (Button::label(voice, NUMBER, ctx), number(option));
        if label.shows() == Shows::Whole {
            Block::Button(Button::theirs(Some(number), label, HudInput::Answer { id, option }))
        } else {
            listed(voice, number, Tone::Dim, ctx)
        }
    }));
    Panel { title: "Pick a voice".to_owned(), blocks }
}
