//! A stand-in for Eileen: answers read from a file, so the whole pipeline runs with no model.

use std::collections::BTreeMap;
use std::time::Duration;

use serde::Deserialize;

use super::run::{Attempt, Driver};
use super::suite::{Allowance, Suite};
use super::{Arm, Cost, Outcome, Trial};

/// Scripted answers, one for each case and arm; every repeat gets the same one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandIn {
    answers: BTreeMap<(String, String, Arm), Attempt>,
}

/// Why a stand-in file cannot be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StandInError {
    /// The file does not parse.
    #[error("the stand-in file is not valid: {0}")]
    Toml(String),
    /// An answer is given twice.
    #[error("the stand-in answers `{case}` of `{skill}` twice on one arm")]
    Twice {
        /// The skill.
        skill: String,
        /// The case.
        case: String,
    },
    /// The suite has a run with no answer.
    #[error("the stand-in has no answer for `{case}` of `{skill}` on one of its arms")]
    NoAnswer {
        /// The skill.
        skill: String,
        /// The case.
        case: String,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    answers: Vec<Answer>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Answer {
    skill: String,
    case: String,
    arm: Arm,
    outcome: Outcome,
    turns: Option<u32>,
    kilotokens: Option<u32>,
    #[serde(default)]
    seconds: u32,
}

impl StandIn {
    /// Reads a stand-in file and checks that it answers every run of `suite`.
    pub fn parse(text: &str, suite: &Suite) -> Result<Self, StandInError> {
        let file: File =
            toml::from_str(text).map_err(|error| StandInError::Toml(error.message().to_owned()))?;
        let mut answers = BTreeMap::new();
        for answer in file.answers {
            let attempt = Attempt {
                outcome: answer.outcome,
                cost: Cost { turns: answer.turns, kilotokens: answer.kilotokens },
                took: Duration::from_secs(u64::from(answer.seconds)),
            };
            let key = (answer.skill, answer.case, answer.arm);
            if answers.contains_key(&key) {
                return Err(StandInError::Twice { skill: key.0, case: key.1 });
            }
            answers.insert(key, attempt);
        }
        for skill in &suite.skills {
            for case in &skill.cases {
                for arm in [Arm::Without, Arm::With] {
                    if !answers.contains_key(&(skill.id.clone(), case.clone(), arm)) {
                        return Err(StandInError::NoAnswer {
                            skill: skill.id.clone(),
                            case: case.clone(),
                        });
                    }
                }
            }
        }
        Ok(Self { answers })
    }
}

impl Driver for StandIn {
    fn run(&mut self, skill: &str, trial: &Trial, _limit: Allowance) -> Attempt {
        let key = (skill.to_owned(), trial.case.clone(), trial.arm);
        self.answers.get(&key).copied().unwrap_or_else(|| Attempt {
            outcome: Outcome::InfraError,
            cost: Cost::default(),
            took: Duration::ZERO,
        })
    }
}
