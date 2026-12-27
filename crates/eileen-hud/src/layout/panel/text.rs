//! The panels made mostly of text: the brain's `---hud---` part, what Eileen learned and knows,
//! a scenario share's preview, a job's changes, a settings proposal, an error, the about panel
//! with its credits, and a question from the user's own Claude session. Their only control is
//! Close, but for an error's Fix button. The others are answered by voice where they ask
//! something, because `HudInput` has no input that answers them by click.

use eileen_contracts::config::DiffLine;
use eileen_contracts::hud::{Credit, HudInput, HudJob, SettingsPanel};
use eileen_contracts::ids::{JobId, Personal};

use super::{BODY, Block, Button, Ctx, GAP, ON_PAGES, Panel, START_LINES, Shows, Tone, Words};

/// The most blocks a Markdown panel is split into.
const MAX_MARKDOWN_BLOCKS: usize = 1_000;

/// The brain's `---hud---` part, up to [`MAX_MARKDOWN_BLOCKS`] blocks and then a line saying
/// the rest was cut. Headings (`#` or an underline of `=` or `-`), bullets (`-`, `*`, `+`),
/// numbered items and paragraphs become blocks, a fenced block's lines stay as they are (its
/// blank lines left out), and a rule is left out; inline markers stay as they are. The text is
/// the model's, so it is shown and never acted on.
pub(super) fn markdown(source: &str, ctx: Ctx<'_>) -> Panel {
    let mut doc = Markdown::default();
    let mut fenced = false;
    for line in source.lines().map(str::trim) {
        if doc.cut {
            break;
        }
        if line.starts_with("```") || line.starts_with("~~~") {
            doc.flush(ctx);
            fenced = !fenced;
        } else if fenced && !line.is_empty() {
            doc.push(Block::line(line, Tone::Dim, ctx));
        } else if line.is_empty() {
            doc.flush(ctx);
        } else if let Some(heading) = heading(line) {
            doc.flush(ctx);
            doc.push(Block::heading(heading, ctx));
        } else if is_underline(line) && !doc.paragraph.is_empty() {
            let title = std::mem::take(&mut doc.paragraph);
            doc.push(Block::heading(&title, ctx));
        } else if is_rule(line) {
            doc.flush(ctx);
        } else if let Some(item) = item(line) {
            doc.flush(ctx);
            doc.push(Block::line(&item, Tone::Plain, ctx));
        } else {
            if !doc.paragraph.is_empty() {
                doc.paragraph.push(' ');
            }
            doc.paragraph.push_str(line);
        }
    }
    doc.flush(ctx);
    let mut blocks = doc.blocks;
    if doc.cut {
        blocks.push(Block::line("The rest was cut.", Tone::Dim, ctx));
    }
    Panel::new("From Eileen", blocks)
}

/// A Markdown part being split into blocks.
#[derive(Default)]
struct Markdown {
    blocks: Vec<Block>,
    /// The paragraph so far.
    paragraph: String,
    /// Whether a block was refused at the bound.
    cut: bool,
}

impl Markdown {
    /// Adds a block, or notes the cut once the bound is reached.
    fn push(&mut self, block: Block) {
        if self.blocks.len() < MAX_MARKDOWN_BLOCKS {
            self.blocks.push(block);
        } else {
            self.cut = true;
        }
    }

    /// Ends the paragraph so far, if any.
    fn flush(&mut self, ctx: Ctx<'_>) {
        if !self.paragraph.is_empty() {
            let paragraph = std::mem::take(&mut self.paragraph);
            self.push(Block::line(&paragraph, Tone::Plain, ctx));
        }
    }
}

/// A `#` heading's text: one to six `#`, then a space.
fn heading(line: &str) -> Option<&str> {
    let text = line.trim_start_matches('#');
    let level = line.len() - text.len();
    ((1..=6).contains(&level) && text.starts_with(' ')).then(|| text.trim())
}

/// A line of `=` or `-` alone, which makes the paragraph above it a heading.
fn is_underline(line: &str) -> bool {
    line.chars().all(|c| c == '=') || line.chars().all(|c| c == '-')
}

/// A rule: three or more of the same `-`, `*` or `_`, spaces allowed between.
fn is_rule(line: &str) -> bool {
    let marks: Vec<char> = line.chars().filter(|c| !c.is_whitespace()).collect();
    marks.len() >= 3 && ['-', '*', '_'].iter().any(|mark| marks.iter().all(|c| c == mark))
}

/// A bullet or a numbered item, as it is shown: a bullet with a dot, a number kept.
fn item(line: &str) -> Option<String> {
    for marker in ["- ", "* ", "+ "] {
        if let Some(text) = line.strip_prefix(marker) {
            return Some(format!("\u{2022} {}", text.trim()));
        }
    }
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    let rest = line.get(digits..)?;
    let numbered = (1..=9).contains(&digits) && (rest.starts_with(". ") || rest.starts_with(") "));
    numbered.then(|| line.to_owned())
}

/// What Eileen learned, one line per skill.
pub(super) fn learned(lines: &[String], ctx: Ctx<'_>) -> Panel {
    let blocks = if lines.is_empty() {
        vec![Block::line("Nothing yet.", Tone::Dim, ctx)]
    } else {
        lines.iter().map(|line| Block::line(line, Tone::Plain, ctx)).collect()
    };
    Panel::new("What I learned", blocks)
}

/// What Eileen knows about the user, one line per fact.
pub(super) fn facts(lines: &[Personal<String>], ctx: Ctx<'_>) -> Panel {
    let blocks = if lines.is_empty() {
        vec![Block::line("Nothing yet.", Tone::Dim, ctx)]
    } else {
        lines.iter().map(|line| Block::line(line.get(), Tone::Plain, ctx)).collect()
    };
    Panel::new("What I know about you", blocks)
}

/// The files a scenario share would send, and how many values were redacted from them.
pub(super) fn scenario_preview(files: &[String], redactions: u32, ctx: Ctx<'_>) -> Panel {
    let redacted = match redactions {
        0 => "Nothing was redacted.".to_owned(),
        1 => "1 value was redacted.".to_owned(),
        count => format!("{count} values were redacted."),
    };
    let tone = if redactions == 0 { Tone::Dim } else { Tone::Warn };
    let mut blocks = vec![Block::line(&redacted, tone, ctx), Block::heading("Files", ctx)];
    blocks.extend(files.iter().map(|file| Block::line(file, Tone::Plain, ctx)));
    Panel::new("What a shared test would send", blocks)
}

/// A job's changes: the diff stat and the test summary, under the job's name.
pub(super) fn diff(job: &JobId, stat: &str, tests: &str, jobs: &[HudJob], ctx: Ctx<'_>) -> Panel {
    let name = jobs.iter().find(|known| known.id == *job).map_or("a job", |known| &known.name);
    let blocks = vec![
        Block::heading("Files", ctx),
        Block::line(stat, Tone::Plain, ctx),
        Block::heading("Tests", ctx),
        Block::line(tests, Tone::Plain, ctx),
    ];
    Panel::new(format!("Changes: {name}"), blocks)
}

/// A settings proposal: what would change, and the sentence Eileen confirms with.
pub(super) fn settings(panel: &SettingsPanel, ctx: Ctx<'_>) -> Panel {
    let mut blocks: Vec<Block> = panel.diff.iter().map(|line| change(line, ctx)).collect();
    blocks.push(Block::body(&panel.confirm_sentence, ctx));
    if panel.needs_yes {
        blocks.push(Block::line("Say yes to apply it.", Tone::Warn, ctx));
    }
    Panel::new("Change settings", blocks)
}

/// One setting that would change.
fn change(line: &DiffLine, ctx: Ctx<'_>) -> Block {
    let detail = match &line.from {
        Some(from) => format!("From {from} to {}", line.to),
        None => format!("Set to {}", line.to),
    };
    Block::entry(line.key.clone(), &detail, Tone::Plain, None, ctx)
}

/// An error in the user's words and, when it offers a fix, the phrase that runs it and a button
/// that sends `Fix` with the error's id. The button says the fix's own label, or "Fix" when that
/// says nothing. It is there only when the user sees all of both texts; without it a line says why,
/// and the phrase.
pub(super) fn error(id: u64, sentence: &str, fix_label: Option<&str>, ctx: Ctx<'_>) -> Panel {
    let error = Words::agreed(sentence, ctx.inner(), BODY, ON_PAGES, ctx);
    let mut rest = Vec::new();
    if let Some(label) = fix_label {
        let label = match Button::label(label, GAP, START_LINES, ctx) {
            label if label.shows() == Shows::Blank => Button::label("Fix", GAP, 1, ctx),
            label => label,
        };
        let unseen =
            error.shows().why_not("The error").or_else(|| label.shows().why_not("The fix"));
        if let Some(why) = unseen {
            let why = format!("{why}, so say \"fix it\" to run the fix.");
            rest.push(Block::line(&why, Tone::Warn, ctx));
        } else {
            rest.push(Block::line("Say \"fix it\" to run the fix.", Tone::Dim, ctx));
            let fix = Button::theirs(None, label, HudInput::Fix { error: id });
            rest.push(Block::Button(fix));
        }
    }
    let mut blocks = vec![Block::Text { words: error, tone: Tone::Plain }];
    blocks.append(&mut rest);
    Panel::new("Something went wrong", blocks)
}

/// The version, the release channel, and each component and model with its licence and
/// attribution.
pub(super) fn about(version: &str, channel: &str, credits: &[Credit], ctx: Ctx<'_>) -> Panel {
    let running = format!("Version {version}, {channel} channel");
    let mut blocks = vec![Block::line(&running, Tone::Plain, ctx), Block::heading("Credits", ctx)];
    blocks.extend(credits.iter().map(|credit| {
        let detail = format!("{}. {}", credit.licence, credit.attribution);
        Block::entry(credit.component.clone(), &detail, Tone::Plain, None, ctx)
    }));
    Panel::new("About Eileen", blocks)
}

/// A question from the user's own Claude session, with its repository when known. The question
/// is the session's text, shown and never acted on; the user answers by voice.
pub(super) fn session_question(
    repo: Option<&Personal<String>>,
    question: &str,
    ctx: Ctx<'_>,
) -> Panel {
    let mut blocks = Vec::new();
    if let Some(repo) = repo {
        blocks.push(Block::line(&format!("In {}", repo.get()), Tone::Dim, ctx));
    }
    blocks.push(Block::quote(question, BODY, Tone::Plain, ctx));
    blocks.push(Block::line("Answer by voice.", Tone::Dim, ctx));
    Panel::new("Your Claude session asks", blocks)
}
