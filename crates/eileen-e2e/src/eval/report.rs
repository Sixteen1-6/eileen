//! The report a person reads: Markdown, in plain words, with every gap named.

use super::run::{Stopped, SuiteRun};
use super::suite::Suite;
use super::{CostKind, LostReason, SkillReport, UnprovenReason, Verdict, cases_needed};

/// Where the answers came from. It heads the report, so a rehearsal is never read as a result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Scripted answers.
    StandIn,
}

/// What a run would do and could prove, printed before it starts.
#[must_use]
pub fn preview(suite: &Suite) -> String {
    let most = suite.estimate();
    let need = cases_needed(suite.skills.len());
    let mut lines = vec![format!(
        "Suite `{}`: {} runs, at most {} model turns and {} minutes (budget: {} and {}).",
        suite.name, most.runs, most.turns, most.minutes, suite.budget.turns, suite.budget.minutes
    )];
    lines.extend(suite.skills.iter().filter(|skill| skill.cases.len() < need).map(|skill| {
        format!(
            "`{}` has {} cases and a verdict takes {need}: this run can only show a direction.",
            skill.id,
            skill.cases.len()
        )
    }));
    joined(&lines)
}

/// The report of a finished suite.
#[must_use]
pub fn markdown(suite: &Suite, run: &SuiteRun, source: Source) -> String {
    let source = match source {
        Source::StandIn => {
            "**A rehearsal with scripted answers. No model ran, so this says nothing about \
             Eileen.**"
        }
    };
    let seconds = run.took.as_secs();
    let mut lines = vec![
        format!("# Evaluation: {}\n\n{source}\n", suite.name),
        format!(
            "{} of {} runs done, {} model turns, {} min {} s.",
            run.done,
            run.planned,
            run.turns,
            seconds / 60,
            seconds % 60
        ),
    ];
    if let Some(stopped) = run.stopped {
        let why = match stopped {
            Stopped::Budget => "the budget might not have covered the next run",
            Stopped::Broken => "several runs in a row broke, for example at a usage limit",
        };
        lines.push(format!("\n**Partial: it stopped early because {why}.**"));
    }
    let cost = match suite.cost {
        CostKind::Turns => "Model turns",
        CostKind::Tokens => "Tokens",
    };
    lines.push(format!(
        "\n| Skill | Verdict | Passed without | Passed with | {cost} | Could have seen |\n\
         |---|---|---|---|---|---|"
    ));
    lines.extend(run.skills.iter().map(row));
    lines.push(
        "\n\"Could have seen\" is about the smallest change in how often it passes that these \
         runs could have shown."
            .to_owned(),
    );
    for skill in run.skills.iter().filter(|skill| !skill.comparison.lost.is_empty()) {
        lost(&mut lines, skill);
    }
    joined(&lines)
}

fn joined(lines: &[String]) -> String {
    let mut text = lines.join("\n");
    text.push('\n');
    text
}

fn row(skill: &SkillReport) -> String {
    let rate = |rate: Option<f64>| rate.map_or_else(|| "no result".to_owned(), percent);
    let cost = skill.comparison.cost.as_ref().map_or_else(
        || "not measured".to_owned(),
        |change| {
            let size = percent(change.mean.abs());
            match change.mean {
                mean if mean < 0.0 => format!("{size} less"),
                mean if mean > 0.0 => format!("{size} more"),
                _ => "the same".to_owned(),
            }
        },
    );
    let seen = skill
        .detectable
        .map_or_else(|| "nothing".to_owned(), |seen| format!("{:.0} points", seen * 100.0));
    format!(
        "| `{}` | {} | {} | {} | {cost} | {seen} |",
        skill.skill,
        verdict(skill.verdict),
        rate(skill.comparison.success_without),
        rate(skill.comparison.success_with),
    )
}

fn verdict(verdict: Verdict) -> String {
    match verdict {
        Verdict::Helps => "**Helps**".to_owned(),
        Verdict::Hurts => "**Hurts**".to_owned(),
        Verdict::NoGain => "**No gain**".to_owned(),
        Verdict::Unproven(reason) => {
            let why = match reason {
                UnprovenReason::TooFewCases { have, need } => {
                    format!("{have} cases counted and it takes {need}")
                }
                UnprovenReason::TooManyLost => "too many runs gave no result".to_owned(),
                UnprovenReason::Mixed => "better on one count and worse on the other".to_owned(),
                UnprovenReason::NotClear => "the difference could be luck".to_owned(),
            };
            format!("Unproven: {why}")
        }
    }
}

fn lost(lines: &mut Vec<String>, skill: &SkillReport) {
    lines.push(format!(
        "\n{} of {} pairs of `{}` do not count:\n",
        skill.comparison.lost.len(),
        skill.comparison.planned,
        skill.skill
    ));
    lines.extend(skill.comparison.lost.iter().map(|pair| {
        let why = match pair.reason {
            LostReason::Missing => "never ran",
            LostReason::Repeated => "reported more than once",
            LostReason::InfraError => "broke for a reason that is not Eileen's",
            LostReason::Ungraded => "got no valid grade",
        };
        format!("- `{}`, repeat {}: {why}", pair.case, u32::from(pair.repeat) + 1)
    }));
}

fn percent(share: f64) -> String {
    format!("{:.0}%", share * 100.0)
}
