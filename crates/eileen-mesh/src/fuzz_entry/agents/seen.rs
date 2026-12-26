//! How often each thing happened, which says how far an input gets.

/// In a book.
#[derive(Default)]
pub(super) struct Settled {
    /// How many calls were allowed, how many of them by the mode, how many yeses by it were not
    /// taken, and how many answers of another computer were not.
    pub(super) allowed: u32,
    pub(super) by_mode: u32,
    pub(super) no_mode: u32,
    pub(super) not_yours: u32,
    /// How often a home named a mode that was on before or that is the other home's, and how many
    /// were on when their home was forgotten.
    pub(super) again: u32,
    pub(super) forgot: u32,
}

/// At a home.
#[derive(Default)]
pub(super) struct Seen {
    pub(super) news: u32,
    pub(super) wants: u32,
    pub(super) settled: u32,
    pub(super) lost: u32,
    pub(super) gone: u32,
    pub(super) answered: u32,
    pub(super) refused: u32,
    pub(super) restarted: u32,
    pub(super) given_up: u32,
    /// How often a mode was shown by the other computer, and how often one waited for its only
    /// agent, line by line, and how many yeses by one that was not shown were kept back.
    pub(super) shown: u32,
    pub(super) early: u32,
    pub(super) kept_back: u32,
    /// How often the answer about a mode came when a newer one was awaited, and how often the other
    /// computer was forgotten that may have had one on.
    pub(super) overtaken: u32,
    pub(super) anew: u32,
    /// How many agents ran on the other computer, line by line.
    pub(super) running: u32,
    pub(super) turned_away: u32,
}
