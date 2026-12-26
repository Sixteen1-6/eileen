//! What [`Asks`](super::Asks) needs of the terminal, of the system and of the way back to the agents.

use std::time::Duration;

use eileen_mesh::serve::Request;
use eileen_platform::{CheckBy, CheckWords};

use super::answer::Answer;

/// Does what [`Asks`](super::Asks) says.
pub(super) trait Out {
    /// How many columns the terminal has, if it says so.
    fn columns(&self) -> Option<usize>;
    /// How many rows it shows at once, if it says so.
    fn rows(&self) -> Option<usize>;
    /// Shows some lines, and says whether anybody can read them.
    fn show(&mut self, lines: &str) -> bool;
    /// Shows what the person is to answer, and says since when they can read it, or `None` when
    /// nobody can. A line that was only begun by then is thrown away.
    fn pose(&mut self, lines: &str) -> Option<Duration>;
    /// Rings the terminal's bell.
    fn ring(&mut self);
    /// Asks the system whether it can ask the person now. No other look is under way, and
    /// [`Asks::can_ask`](super::Asks::can_ask) hears what it says.
    fn can_ask(&mut self);
    /// Opens the system's check. None is open, and [`Asks::checked`](super::Asks::checked) hears
    /// how it ended.
    fn check(&mut self, words: CheckWords, by: CheckBy);
    /// Takes that check back. It ends as any other does, once its window has gone.
    fn take_back(&mut self);
    /// Sends an answer. [`Asks::settled`](super::Asks::settled) hears how that went.
    fn send(&mut self, request: &Request, answer: Answer);
}
