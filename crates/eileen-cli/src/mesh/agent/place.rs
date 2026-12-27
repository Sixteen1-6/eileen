//! Where an agent works, and what is Eileen's own on its computer: what the rule for its calls has to
//! know beside the call (`eileen_core::tiers::Here`).

use std::collections::BTreeMap;
use std::fmt;

use eileen_core::tiers::Here;

/// Where an agent works.
#[derive(Clone, PartialEq, Eq)]
pub struct Place {
    /// The whole path of its folder.
    pub folder: String,
    /// The home folder of the user it runs as. Empty where nobody knows it.
    pub home: String,
    /// The environment of its CLI, without the secrets that Eileen puts there. On Windows the names
    /// are in capitals.
    pub variables: BTreeMap<String, String>,
    /// Eileen's data folder, by each path it is known by.
    pub data: Vec<String>,
    /// What is open in that one all the same.
    pub work: Vec<String>,
    /// Eileen's programs.
    pub program: Vec<String>,
    /// Whether its CLI gives every shell line to a shell as it stands. One that is too old for that
    /// may answer some by its own reading of them.
    pub reads_as_judged: bool,
}

impl Place {
    /// The same, for the rule.
    pub(super) fn here(&self) -> Here<'_> {
        Here {
            home: &self.home,
            folder: &self.folder,
            variables: &self.variables,
            data: &self.data,
            work: &self.work,
            program: &self.program,
            reads_as_judged: self.reads_as_judged,
        }
    }
}

/// Shows none of it: it is personal, and the variables can hold the user's secrets.
impl fmt::Debug for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Place").finish_non_exhaustive()
    }
}
