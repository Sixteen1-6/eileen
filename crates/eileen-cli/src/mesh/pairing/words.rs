//! What the person at each computer reads while the two are paired.
//!
//! - **Only one thing on a screen is there to compare**: the value made of both computers' keys.
//!   So neither command shows a fingerprint, which would look like it.
//! - **A question says what a screen without one means.** Whoever only answers in the place of the
//!   computer that showed the code leaves that one's screen as it was.
//! - **What a yes allows stands with each question**, not only before the code.
//! - **Nothing says "nothing changed" when that is not known.** One of the two can end up paired
//!   alone when their connection breaks in the last moment ([`eileen_mesh::conn::Agreed`]).

use std::net::SocketAddr;

use eileen_mesh::conn::End;
use eileen_mesh::link::{Comparison, LinkError};

use super::super::USUAL;

/// Asked on both computers, under the value that both show.
pub(super) const SAME: &str = "Do both show the same? Type yes, or press only Enter if not:";
/// Asked after a yes.
pub(super) const NAME: &str = "Name for the other computer:";
/// Asked where the code is typed.
pub(super) const CODE: &str = "Code (press only Enter to stop):";
pub(super) const PLACE: &str = "Where the other computer is, as it shows it (HOST:PORT):";

/// After what is neither a yes nor a no.
pub(super) const ONLY_YES: &str = "Only the whole word yes goes on.";
/// After an empty name, or one more yes.
pub(super) const NO_NAME: &str =
    "It needs a name, such as laptop. Type no if you do not want to pair the two after all.";
/// After what is no place.
pub(super) const NO_PLACE: &str =
    "It needs an address and a port, as the other computer shows them, such as 192.0.2.7:46370.";

/// After a name.
pub(super) const OTHER_TOO: &str =
    "Now answer the question on the other computer too, if you have not yet.";

pub(super) const TAKEN: &str = "Another computer has that name already. Give this one its own.";
pub(super) const WRONG_CODE: &str =
    "The code did not match, or another computer has just used it. Look at it again.";
pub(super) const NOTHING: &str = "Nothing changed.";

/// Shown when the program is told to stop after both people said yes.
pub(super) const FINISHES: &str = "\nYou both said yes already, so this is finished first. It \
     takes 10 seconds at the most. Press Ctrl+C again to end at once.";

/// Shown when it was told to stop after only this person said yes. Theirs was taken back, and the
/// other computer may have heard it just before.
pub(super) const TAKEN_BACK: &str = "Nothing changed here. If the other computer says that the \
     two are paired, pair them once more, or run `eileen mesh forget` there.";

/// Shown before the code is asked for (BUILD.md section 6.13).
pub(super) const ALLOWS: &str = "If you go on, whoever sits at the other computer can start \
     agents on this one. They run programs here, and read and change files, with your own access, \
     and that person may let them do so without asking. This lasts until you run `eileen mesh \
     forget` here.\n";

/// How far the person at this computer came.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Stage {
    /// They were not asked yet.
    #[default]
    Before,
    /// The question stands.
    Asked,
    /// They said no.
    No,
    /// They said yes, and gave a name.
    Yes,
}

/// Which of the two this computer is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Side {
    /// It shows the code, and will give the orders. It listens there.
    Home(SocketAddr),
    /// The code is typed on it.
    Other,
}

impl Side {
    /// The question about the computer that has the same code.
    pub(super) fn question(self, comparison: Comparison) -> String {
        match self {
            Self::Home(_) => format!(
                "A computer has the code. Look at your other computer: it is that one only if it \
                 shows the same as here, in every group.\n\n    {comparison}\n\nIf it does, type \
                 yes. Your own Claude can then start agents there, and nobody there can start any \
                 here. If it shows anything else, or nothing, somebody else has the code: press \
                 only Enter to turn them away."
            ),
            Self::Other => format!(
                "The code is right. Look at the computer that showed it: you reached that one \
                 only if it shows the same as here, in every group.\n\n    {comparison}\n\nIf it \
                 does, type yes. Whoever sits at it can then start agents here that run programs \
                 and change files with your access, and may let them do so without asking. If it \
                 shows anything else, or nothing, somebody else has the code: press only Enter to \
                 stop."
            ),
        }
    }

    /// After a no here.
    pub(super) const fn refused(self) -> &'static str {
        match self {
            Self::Home(_) => {
                "You turned it away. Nothing changed. The code is used up, so run `eileen mesh \
                 pair` again for a new one."
            }
            Self::Other => {
                "Nothing changed. The code is used up, so run `eileen mesh pair` there again if \
                 you want to join it after all."
            }
        }
    }

    /// Once the two are paired. `label` is what the person called the other one.
    pub(super) fn paired(self, label: &str) -> String {
        match self {
            Self::Home(at) => {
                // The other computer remembers where it reached this one.
                let here = if at == USUAL { String::new() } else { format!(" --listen {at}") };
                format!(
                    "{label} is paired with this computer. Now run `eileen mesh serve{here}` here \
                     and `eileen mesh serve` there, and leave both running."
                )
            }
            Self::Other => format!(
                "This computer takes orders from {label} now. Run `eileen mesh serve` here, and \
                 leave it running."
            ),
        }
    }

    /// How the two are paired once more.
    const fn again(self) -> &'static str {
        match self {
            Self::Home(_) => {
                "Run `eileen mesh pair` here again, and the command that it shows there."
            }
            Self::Other => "Run `eileen mesh pair` on the other computer again, and join it here.",
        }
    }

    /// When the connection broke after both people had said yes.
    pub(super) fn broke(self) -> String {
        self.unsure("The connection broke before the pairing was finished.")
    }

    /// When this computer did not pair, and the other one may have.
    fn unsure(self, why: &str) -> String {
        format!(
            "{why} Nothing changed on this computer, but the other one may count the two as \
             paired. Pair them once more to put that right. {}",
            self.again()
        )
    }

    /// Why the two were not paired, which ended so when the person here was at `stage`, and what
    /// to do about it.
    pub(super) fn ended(self, stage: Stage, end: End) -> String {
        let neither = |why: &str| format!("{why} Nothing changed on either. {}", self.again());
        match (stage, end) {
            (_, End::Refused) => neither("The other computer said no."),
            // The other computer goes away too when nobody answers it.
            (Stage::Yes, End::Cut | End::Silent) => self.unsure(
                "Nobody answered on the other computer, or the connection broke before the \
                 pairing was finished.",
            ),
            (Stage::Yes, End::Link(LinkError::Late)) => {
                neither("Nobody answered on the other computer in time.")
            }
            (Stage::Asked, End::Link(LinkError::Late)) => {
                neither("Two minutes went by before you were done here.")
            }
            (Stage::Asked, End::Cut) => neither("The other computer left before you were done."),
            (Stage::Before, End::Unreachable) => {
                "The other computer could not be reached. `eileen mesh pair` has to run on it, and \
                 its firewall has to let this one through. If the address it shows does not work \
                 here, use another of its addresses, or its name."
                    .to_owned()
            }
            (Stage::Before, End::Cut) => {
                "That code is not on show there any more. Run `eileen mesh pair` there again."
                    .to_owned()
            }
            (Stage::Before, End::Link(LinkError::Late | LinkError::Hello)) => {
                "What answers there is not `eileen mesh pair`. Look at the address again."
                    .to_owned()
            }
            (_, end) => {
                format!("The computers were not paired: {end}. Nothing changed here.")
            }
        }
    }
}

/// What to do on the other computer, which reaches this one at `place`.
pub(super) fn invites(place: &str, code: &str) -> String {
    format!(
        "On the other computer, run\n\n    eileen mesh join {place}\n\nand type this code there \
         within a minute. It is good for one computer.\n\n    {code}\n\nIf this computer asks \
         whether eileen may take connections from others, allow it.\n"
    )
}

#[cfg(test)]
mod tests {
    use eileen_mesh::link::PairingCode;

    use super::*;

    const HOME: Side = Side::Home(USUAL);

    #[test]
    fn why_the_two_were_not_paired_depends_on_how_far_they_came() {
        let late = End::Link(LinkError::Late);
        for (side, stage, end, words) in [
            (Side::Other, Stage::Before, End::Unreachable, "`eileen mesh pair` has to run on it"),
            (Side::Other, Stage::Before, End::Cut, "not on show there any more"),
            (Side::Other, Stage::Before, late, "is not `eileen mesh pair`"),
            (Side::Other, Stage::Before, End::Link(LinkError::Hello), "is not `eileen mesh pair`"),
            (
                Side::Other,
                Stage::Before,
                End::Link(LinkError::NoCommonVersion),
                "update Eileen on the older one",
            ),
            (HOME, Stage::Asked, End::Refused, "The other computer said no."),
            (HOME, Stage::Yes, End::Refused, "The other computer said no."),
            (HOME, Stage::Asked, End::Cut, "left before you were done"),
            (HOME, Stage::Asked, late, "went by before you were done here"),
            (HOME, Stage::Yes, late, "Nobody answered on the other computer"),
            (HOME, Stage::Yes, End::Silent, "may count the two as paired"),
            (Side::Other, Stage::Yes, End::Cut, "Nobody answered on the other computer, or the"),
            (HOME, Stage::Yes, End::Link(LinkError::Tampered), "does not check out"),
        ] {
            let said = side.ended(stage, end);
            assert!(said.contains(words), "{stage:?} {end:?}: {said}");
            // Each says what became of it, and only where that is known.
            let unsure = stage == Stage::Yes && matches!(end, End::Cut | End::Silent);
            assert_eq!(said.contains("Nothing changed on this computer, but"), unsure, "{said}");
        }
    }

    #[test]
    fn both_say_where_to_go_on_from() {
        for (side, ours) in [(HOME, "`eileen mesh pair` here again"), (Side::Other, "join it here")]
        {
            for said in [side.broke(), side.ended(Stage::Asked, End::Refused)] {
                assert!(said.contains(ours), "{said}");
            }
        }
        // The usual address needs no word, and another one has to be given again.
        assert!(HOME.paired("laptop").contains("`eileen mesh serve` here"));
        let other = Side::Home(SocketAddr::from(([192, 0, 2, 7], 1)));
        assert!(other.paired("laptop").contains("`eileen mesh serve --listen 192.0.2.7:1` here"));
    }

    #[test]
    fn what_to_type_stands_on_lines_of_its_own() {
        let code = PairingCode::from_random([7; 20]).text();
        let shown = invites("192.0.2.7:46370", &code);
        let set_in: Vec<_> = shown.lines().filter_map(|line| line.strip_prefix("    ")).collect();
        assert_eq!(set_in, ["eileen mesh join 192.0.2.7:46370", code.as_str()]);
    }
}
