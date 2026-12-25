//! What [`Asks`](super::Asks) needs of the terminal, of the system, of the disk and of the way back to
//! the agents.

use std::io;
use std::time::Duration;

use eileen_contracts::ids::BypassId;
use eileen_contracts::mesh::Bypass;
use eileen_mesh::node::MachineId;
use eileen_mesh::serve::{Request, Shows};
use eileen_platform::{CheckBy, CheckWords};

use super::allow::There;
use super::answer::Answer;
use super::record::Row;

/// Does what [`Asks`](super::Asks) says.
pub(super) trait Out {
    /// The time now. It is later than the one that an event came with where the terminal stood still
    /// since.
    fn now(&mut self) -> Duration;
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

    /// Whoever everything can be allowed for.
    fn there(&self) -> There;
    /// A new id for one time that it is.
    fn id(&mut self) -> BypassId;
    /// Whether that can be put on record.
    fn can_record(&mut self) -> io::Result<()>;
    /// Puts this on record, and waits until it is there.
    fn records(&mut self, row: &Row<'_>) -> io::Result<()>;
    /// The file in which that stands now.
    fn record_file(&self) -> String;
    /// Tells this computer for whom everything is allowed there from now on, all of it.
    fn allows(&mut self, machine: &MachineId, all: Vec<Bypass>);
    /// Whether that computer shows it to whoever sits there.
    fn shown(&self, machine: &MachineId, id: BypassId) -> Shows;
}
