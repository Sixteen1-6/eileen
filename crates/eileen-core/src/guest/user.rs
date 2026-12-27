//! Who counts as the user, for what only they can do with an outside agent (BUILD.md section
//! 2.19): ask to connect one after a No, raise it, answer a question about it, stop it, let it go
//! on, or have Eileen ask for it again.

use eileen_contracts::ids::ConnectorId;
use eileen_contracts::jobs::TurnSource;

/// The user's own input: what stops an agent, lets it go on or gives it more takes one.
/// [`User::behind`] alone makes one, so nothing an agent, a worker, a replay or a page says can.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct User {
    /// It came one of the ways that can answer an approval (section 2.5).
    pub(super) approves: bool,
}

impl User {
    /// The user, if they are behind what came from `source`. `eileen say` and a Claude session
    /// are programs, whoever started them, a job event and a scenario are Eileen's own, and of
    /// the connectors only the user's phone speaks for them. No arm catches all, so a new source
    /// must say what it is.
    #[must_use]
    pub fn behind(source: &TurnSource) -> Option<Self> {
        match source {
            TurnSource::Voice | TurnSource::Hud | TurnSource::Hotkey => {
                Some(Self { approves: true })
            }
            TurnSource::Typed | TurnSource::Tray => Some(Self { approves: false }),
            TurnSource::Connector(connector) => {
                is_phone(connector).then_some(Self { approves: false })
            }
            TurnSource::Cli
            | TurnSource::ClaudeSession
            | TurnSource::JobEvent
            | TurnSource::Scenario
            | TurnSource::FirstRun => None,
        }
    }
}

/// Whether a connector is the user's paired phone: `phone`, or a part of it such as `phone.main`.
fn is_phone(connector: &ConnectorId) -> bool {
    connector.as_str().split('.').next() == Some("phone")
}

#[cfg(test)]
mod tests {
    use eileen_contracts::ids::ConnectorId;
    use eileen_contracts::jobs::TurnSource;

    use super::User;

    #[test]
    fn only_the_users_own_input_is_theirs_and_not_all_of_it_can_approve() {
        let connector = |id: &str| TurnSource::Connector(ConnectorId::new(id).unwrap());
        let (approves, commands) = (Some(true), Some(false));
        let sources = [
            (TurnSource::Voice, approves),
            (TurnSource::Hud, approves),
            (TurnSource::Hotkey, approves),
            (TurnSource::Typed, commands),
            (TurnSource::Tray, commands),
            (connector("phone"), commands),
            (connector("phone.main"), commands),
            (connector("home"), None),
            (connector("phonebook"), None),
            (connector("pc.phone"), None),
            (TurnSource::Cli, None),
            (TurnSource::ClaudeSession, None),
            (TurnSource::JobEvent, None),
            (TurnSource::Scenario, None),
            (TurnSource::FirstRun, None),
        ];
        for (source, theirs) in sources {
            assert_eq!(User::behind(&source).map(|user| user.approves), theirs, "{source:?}");
        }
    }
}
