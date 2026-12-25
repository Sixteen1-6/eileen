//! How the strip's room goes to what waits for the user: the open approvals, the row about a job
//! that holds the foreground or was stopped, and the open panel.
//!
//! Each of them can show in more than one size. [`Waiting::share`] starts with none and makes one
//! after the other larger wherever all of it still fits, in this order:
//!
//! 1. the first question that can be allowed, if only from page to page, then the line that names
//!    what has no room, then four lines of the question;
//! 2. what else can be answered beside it: the job's row, the panel's title, a page of the panel
//!    with all of its answers, and each other question that is short;
//! 3. comfort: eight lines of the question, all of it at once, the starts of the others, all of
//!    those, longer pages.
//!
//! So what comes earlier never loses its room to what comes later, and nothing that waits is left
//! out without a word where the question leaves room for one line.

use super::pager::PAGER;
use super::panel::Heights;
use super::strip::{ANSWERS, Asked, CONTROL, tall};
use super::words::{START_LINES, WHOLE_LINES};
use super::{Ctx, LINE, SMALL_LINE};

/// The lines that a page of a question has before another long question shows any of its own.
const PAGE_LINES: u32 = 8;

/// How much of an open approval shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Part {
    /// None of it: a line says how many wait.
    Nothing,
    /// The start of its summary.
    Start,
    /// Pages of so many lines of its summary, or all of it where that takes no more room.
    Pages(u32),
    /// All of its summary at once.
    Whole,
}

impl Part {
    /// The height of its row in device-independent pixels, or `None` when `asked` cannot show so.
    fn height(self, asked: &Asked<'_>) -> Option<u32> {
        let whole = asked.can_show_whole().then(|| asked.height());
        match self {
            Self::Nothing => Some(0),
            Self::Start => Some(asked.start_height()),
            Self::Pages(lines) => asked.can_be_read().then(|| {
                let page = LINE.saturating_mul(lines).saturating_add(PAGER + ANSWERS);
                whole.map_or(page, |whole| whole.min(page))
            }),
            Self::Whole => whole,
        }
    }
}

/// What waits for the user.
#[derive(Debug)]
pub(super) struct Waiting<'w> {
    /// The open approvals that may show, in the order they were asked.
    pub(super) asked: &'w [Asked<'w>],
    /// How many are open besides those.
    pub(super) more: usize,
    /// Whether a job holds the foreground or was stopped.
    pub(super) job: bool,
    /// The heights that the open panel can have.
    pub(super) panel: Option<Heights>,
}

/// What shows of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Shown {
    /// How much of each approval.
    pub(super) questions: Vec<Part>,
    /// Whether the row about the job does.
    pub(super) job: bool,
    /// The height that the open panel has at least, or 0 when it does not show.
    pub(super) panel: u32,
    /// Whether what does not show, if anything, is named on a line.
    pub(super) names_rest: bool,
}

impl Waiting<'_> {
    /// What shows of it in `room` pixels.
    pub(super) fn share(&self, room: u32, ctx: Ctx<'_>) -> Shown {
        let questions = vec![Part::Nothing; self.asked.len()];
        let shown = Shown { questions, job: false, panel: 0, names_rest: false };
        let mut strip = Sharing { waiting: self, room, shown, ctx };
        let all = 0..self.asked.len();
        let short = |at: &usize| self.asked.get(*at).is_some_and(Asked::is_short);

        // Without one that can be allowed, there may be one to deny. When none has room, nothing
        // larger of the first has either.
        let mut one = all.clone().find(|at| strip.show(*at, Part::Pages(1)));
        one = one.or_else(|| all.clone().find(|at| strip.show(*at, Part::Start)));
        let first = one.unwrap_or_default();
        // A short one takes a moment to answer, and then the rest has its room.
        if short(&first) {
            strip.show(first, Part::Whole);
        }
        strip.grant(|shown| shown.names_rest = true);
        strip.lengthen(first, START_LINES);

        // The panel comes before the other questions, which take the first one's place when that is
        // answered. It can also be what the user asked about the question.
        strip.grant(|shown| shown.job = self.job);
        if let Some(Heights { title, page, answers, .. }) = self.panel {
            for height in [title, page, answers] {
                strip.grant(|shown| shown.panel = height);
            }
        }
        for at in all.clone().filter(short) {
            strip.show(at, Part::Whole);
        }

        strip.lengthen(first, PAGE_LINES);
        strip.show(first, Part::Whole);
        for at in all.clone() {
            strip.show(at, Part::Start);
        }
        for at in all {
            // One at a time is in pages: two would each have half the room and twice the pages.
            if !strip.show(at, Part::Whole) && strip.in_pages().is_none() {
                strip.show(at, Part::Pages(PAGE_LINES));
            }
        }
        if let Some(at) = strip.in_pages() {
            let later = self.panel.map_or(0, |panel| panel.later);
            strip.grant(|shown| shown.panel = later.max(shown.panel));
            strip.lengthen(at, WHOLE_LINES);
        }
        strip.shown
    }

    /// The line that names what `shown` leaves out, if anything.
    pub(super) fn line(&self, shown: &Shown) -> Option<String> {
        let (approvals, job, panel) = self.left_out(shown);
        let noun = if approvals == 1 { "approval" } else { "approvals" };
        if approvals > 0 && !job && !panel {
            return Some(format!("{approvals} more {noun} waiting"));
        }
        let names = [
            (approvals > 0).then(|| format!("{approvals} {noun}")),
            job.then(|| "a job".to_owned()),
            panel.then(|| "a panel".to_owned()),
        ];
        let names: Vec<_> = names.into_iter().flatten().collect();
        let (last, rest) = names.split_last()?;
        let and = if rest.is_empty() { "" } else { " and " };
        Some(format!("No room for {}{and}{last}", rest.join(", ")))
    }

    /// How many approvals `shown` leaves out, and whether it leaves out the job and the panel.
    fn left_out(&self, shown: &Shown) -> (usize, bool, bool) {
        let hidden = shown.questions.iter().filter(|part| **part == Part::Nothing).count();
        let panel = self.panel.is_some() && shown.panel == 0;
        (self.more + hidden, self.job && !shown.job, panel)
    }

    /// The pixels that `shown` takes, or `None` when an approval cannot show so.
    fn height(&self, shown: &Shown, ctx: Ctx<'_>) -> Option<u32> {
        let line = shown.names_rest && self.left_out(shown) != (0, false, false);
        let line = if line { SMALL_LINE } else { 0 };
        let job = if shown.job { CONTROL } else { 0 };
        let mut height = 0_u32;
        let questions = self.asked.iter().zip(&shown.questions);
        let questions = questions.map(|(asked, part)| part.height(asked));
        for row in questions.chain([line, job, shown.panel].map(Some)) {
            let row = row?;
            height = height.saturating_add(if row > 0 { tall(row, ctx) } else { 0 });
        }
        Some(height)
    }
}

/// The room while it is given out.
struct Sharing<'w> {
    waiting: &'w Waiting<'w>,
    /// In pixels.
    room: u32,
    shown: Shown,
    ctx: Ctx<'w>,
}

impl Sharing<'_> {
    /// Makes `change` to what shows if all of it still fits then, and says whether it did.
    fn grant(&mut self, change: impl FnOnce(&mut Shown)) -> bool {
        let mut larger = self.shown.clone();
        change(&mut larger);
        let height = self.waiting.height(&larger, self.ctx);
        let fits = height.is_some_and(|height| height <= self.room);
        if fits {
            self.shown = larger;
        }
        fits
    }

    /// Shows at least that much of the approval in this place if it fits, and says whether it does.
    fn show(&mut self, at: usize, part: Part) -> bool {
        self.grant(|shown| {
            if let Some(shows) = shown.questions.get_mut(at) {
                *shows = part.max(*shows);
            }
        })
    }

    /// Makes the pages of the approval in this place longer, up to so many lines, as far as they
    /// fit.
    fn lengthen(&mut self, at: usize, most: u32) {
        let longer = |lines: &u32| self.show(at, Part::Pages(*lines));
        (1..=most).take_while(longer).for_each(drop);
    }

    /// The place of the approval that shows in pages.
    fn in_pages(&self) -> Option<usize> {
        self.shown.questions.iter().position(|part| matches!(part, Part::Pages(_)))
    }
}
