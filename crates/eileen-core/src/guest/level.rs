//! What an outside agent may call (BUILD.md section 2.19, "Levels").

use eileen_contracts::jobs::Toolset;
use eileen_contracts::tools::toolset_members;

/// How much of Eileen's tools an agent has. The second level holds all of the first.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    /// Open apps, pages and files, arrange windows, play media, and move around and render in
    /// Resolve. Of the user's work the agent sees window titles, the site open in each browser
    /// window, what is playing and the state of the Resolve timeline.
    #[default]
    Actions,
    /// Everything in the `desktop` and `apps` toolsets: the screen, the text in windows, the
    /// pointer and the keyboard, documents.
    SeeAndControl,
}

/// The tools of [`Level::Actions`]: the brain's `act` toolset with `desktop_windows`, which shows
/// what can be arranged, and without `apps_recent`, which reads what the user did.
const ACTIONS: [&str; 9] = [
    "desktop_windows",
    "desktop_launch_app",
    "desktop_window",
    "desktop_volume",
    "apps_open_url",
    "apps_open_uri",
    "apps_open_path",
    "apps_media",
    RESOLVE,
];

/// The tool of which [`Level::Actions`] has only some ops.
const RESOLVE: &str = "apps_resolve";

/// Those ops: the ones that read the timeline, move around in the project or render it. None
/// changes the edit but `marker_add`.
const RESOLVE_OPS: [&str; 17] = [
    "hello",
    "timeline_info",
    "projects_recent",
    "timelines",
    "current_item",
    "versions",
    "fusion_comps",
    "markers",
    "render_status",
    "is_rendering",
    "open_page",
    "goto",
    "goto_timecode",
    "set_timeline",
    "marker_add",
    "load_project",
    "render_start",
];

impl Level {
    /// Whether an agent of this level may call `op` of `tool`; `op` is empty for a tool without
    /// ops, as in a `ToolSpec`.
    #[must_use]
    pub fn serves(self, tool: &str, op: &str) -> bool {
        self.tools().any(|served| served == tool)
            && (self > Self::Actions || tool != RESOLVE || RESOLVE_OPS.contains(&op))
    }

    /// The tools an agent of this level sees: no other is listed to it.
    pub fn tools(self) -> impl Iterator<Item = &'static str> {
        let sets: [&'static [&'static str]; 2] = match self {
            Self::Actions => [&ACTIONS, &[]],
            Self::SeeAndControl => {
                [toolset_members(Toolset::Desktop), toolset_members(Toolset::Apps)]
            }
        };
        sets.into_iter().flatten().copied()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use eileen_contracts::jobs::Toolset;
    use eileen_contracts::tools::{input_schemas, toolset_members};
    use serde_json::Value;

    use super::{Level, RESOLVE, RESOLVE_OPS};

    /// The ops of `apps_resolve`, as its argument struct has them.
    fn resolve_ops() -> BTreeSet<String> {
        let inputs = input_schemas();
        let schema = &inputs[RESOLVE].schema;
        let variants = schema["$defs"]["ResolveOp"]["oneOf"].as_array().unwrap();
        let tag = |variant: &Value| {
            let named = variant["const"].as_str().map(str::to_owned);
            named.unwrap_or_else(|| variant["required"][0].as_str().unwrap().to_owned())
        };
        variants.iter().map(tag).collect()
    }

    #[test]
    fn actions_are_the_act_tools_that_read_nothing_the_user_did() {
        let mut expected: BTreeSet<&str> = toolset_members(Toolset::Act).iter().copied().collect();
        assert!(expected.remove("apps_recent"), "the act toolset has it");
        assert!(expected.insert("desktop_windows"), "the act toolset lacks it");
        assert_eq!(Level::Actions.tools().collect::<BTreeSet<_>>(), expected, "the first level");
    }

    #[test]
    fn seeing_and_control_are_both_toolsets_and_no_other_tool_there_is() {
        let both = [Toolset::Desktop, Toolset::Apps].map(toolset_members).concat();
        for tool in input_schemas().into_keys() {
            let served = Level::SeeAndControl.serves(tool, "");
            assert_eq!(served, both.contains(&tool), "{tool} in the second level");
            assert!(served || !Level::Actions.serves(tool, ""), "{tool} goes when it is raised");
        }
        for op in resolve_ops() {
            assert!(Level::SeeAndControl.serves(RESOLVE, &op), "{op} is in the second level");
        }
    }

    #[test]
    fn the_first_level_moves_marks_and_renders_in_resolve() {
        let ops = resolve_ops();
        for op in RESOLVE_OPS {
            assert!(ops.contains(op), "{op} is an op of {RESOLVE}");
        }
        let kept: Vec<&str> = ops
            .iter()
            .map(String::as_str)
            .filter(|op| !Level::Actions.serves(RESOLVE, op))
            .collect();
        let edits = [
            "add_version",
            "apply_drx",
            "delete_fusion_comp",
            "export_still",
            "export_stills",
            "import_fusion_comp",
            "load_fusion_comp",
            "load_version",
        ];
        assert_eq!(kept, edits, "a new op is kept from the first level until it is listed");
        assert!(!Level::Actions.serves(RESOLVE, ""), "nor does it run without an op");
    }
}
