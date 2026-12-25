//! The tools that the server lists (BUILD.md sections 2.6 and 3.3.9), with what the model reads of
//! each. Only a tool that is built is listed, so that no model plans with one that would refuse.

use std::time::Duration;

use eileen_contracts::core_io::Rung;
use eileen_contracts::ids::ConnectorId;
use eileen_contracts::jobs::Tier;
use eileen_contracts::tools::{ObservesRule, ResultBudget, TierRule, ToolSpec};
use eileen_mcp::catalogue::{self, CatalogueError, Op, Tool};

/// The connector that serves them.
pub const CONNECTOR: &str = "pc.desktop";

/// How much text an answer may hold that is not the outline of a window.
pub const BUDGET: ResultBudget = match ResultBudget::new(1_500) {
    Some(budget) => budget,
    None => ResultBudget::MAX,
};

/// How long the server may take to answer a call that asks one app something: the app's own
/// deadline, and the list of the windows before it.
pub(crate) const LONGEST: Duration = Duration::from_millis(7_500);

/// How long the core waits for that answer.
const ONE_APP_MS: u32 = 8_000;

/// The specs of the tools that are built.
///
/// # Errors
///
/// [`CatalogueError`] for a tool that does not match its contract, which this crate's tests rule
/// out.
pub fn specs(connector: &ConnectorId) -> Result<Vec<ToolSpec>, CatalogueError> {
    let by_target = |name, description| read(name, description, ObservesRule::ByTarget);
    let tools = vec![
        by_target(
            "desktop_state",
            "Says what the user is looking at: the window in front, what has the focus, the marked \
             text, the screens and the open windows. Ask for the detail \"full\" to know where each \
             window is. What cannot be read right now is named as not known. Of a window that the \
             user keeps private only the app and the place are told.",
        ),
        by_target(
            "desktop_windows",
            "Lists the open windows from front to back. Each has the hwnd that the other desktop \
             tools take, its app, its title and where it is. One that is hidden or on another \
             desktop is listed, but cannot be read or changed while it is.",
        ),
    ];
    catalogue::specs(connector, tools)
}

/// A tool that changes nothing.
fn read(name: &'static str, description: &'static str, observes: ObservesRule) -> Tool {
    let op = Op::new("", TierRule::Fixed(Tier::Observe), observes);
    Tool {
        name,
        description,
        ops: vec![Op { read_only: true, idempotent: true, ..op }],
        timeout_ms: ONE_APP_MS,
        budget: BUDGET.tokens(),
        rung: Rung::Uia,
    }
}

#[cfg(test)]
mod tests {
    use eileen_contracts::ids::ConnectorId;

    use super::{CONNECTOR, specs};

    #[test]
    fn every_tool_matches_its_contract_and_says_first_what_it_does() {
        let specs = specs(&ConnectorId::new(CONNECTOR).unwrap()).unwrap();
        let names: Vec<_> = specs.iter().map(|spec| spec.name.as_str()).collect();
        let expected = ["desktop_state", "desktop_windows"];
        assert_eq!(names, expected, "what is built, and nothing else");
        let mut read = 0;
        for spec in &specs {
            let first = spec.description.split(['.', ':']).next().unwrap();
            assert!(first.len() < 90, "{}: a list shows its first words: {first}", spec.name);
            read += spec.name.as_str().len() + spec.description.len();
            read += spec.input_schema.to_string().len();
        }
        assert!(read < 15_000, "every model reads the whole list: {read} bytes");
    }
}
