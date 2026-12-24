//! The timed requests of BUILD.md section 4.7. These definitions describe what to
//! measure, independently of the desktop fixtures and the event log of a particular run.

use std::io::{self, Write};

use Measure::{Check, Count, Percent, Record, Time};

struct Benchmark {
    id: &'static str,
    request: &'static str,
    venue: Venue,
    requires: &'static [&'static str],
    plan: Plan,
    measures: &'static [Measure],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Venue {
    Owner,
    CiAndOwner,
    OwnerNightly,
    Fleet,
}

/// The repetitions within one benchmark, separate from alternating base and head binaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Plan {
    Scenario,
    LearningPairs(&'static [(&'static str, &'static str)]),
    LearningCurve { runs: u8 },
    Brain { turns: u8 },
}

/// Only timed phases become latency samples. Keep outcomes and context alongside them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Measure {
    Time(&'static str),
    Count(&'static str),
    Percent(&'static str),
    Check(&'static str),
    OwnerCheck(&'static str),
    Record(&'static str),
    SharpnessGain { min_pct: u8 },
    DeepAnswerP50 { pooled_s: u16, cold_s: u16 },
}

const RESOLVE: &[&str] = &["Resolve Studio", "real Claude", "hot spare off"];

/// The image editors reach the target differently but the edit has the same pass criteria.
const fn image_edit(ready: &'static str, target: &'static str) -> [Measure; 10] {
    [
        Time(ready),
        Time(target),
        Time("worker start"),
        Record("pooled or cold start and admission rule"),
        Time("crop confirmation"),
        Time("correction applied"),
        Measure::SharpnessGain { min_pct: 15 },
        Check("owner confirms the result"),
        Time("total"),
        Count("worker turns"),
    ]
}

const CATALOGUE: &[Benchmark] = &[
    Benchmark {
        id: "B1",
        request: "Open the video editor, go to 15:30 and make the face of the girl on the right \
                  less blurry.",
        venue: Venue::Owner,
        requires: RESOLVE,
        plan: Plan::Scenario,
        measures: &image_edit(
            "end of speech to Resolve ready, including launch",
            "playhead at 15:30, read back through the bridge",
        ),
    },
    Benchmark {
        id: "B2",
        request: "Open Photoshop, open the image where I was editing the girl at the beach, \
                  and make her face less blurry.",
        venue: Venue::Fleet,
        requires: &["photoshop"],
        plan: Plan::Scenario,
        measures: &image_edit(
            "end of speech to Photoshop ready, including launch",
            "beach image open",
        ),
    },
    Benchmark {
        id: "B3",
        request: "Launch three agents to fix the flaky login tests in the demo repo",
        venue: Venue::CiAndOwner,
        requires: &["flaky-login fixture"],
        plan: Plan::Scenario,
        measures: &[
            Time("start per agent"),
            Record("warm or cold start per agent"),
            Time("first narration per job"),
            Time("all jobs finished"),
            Check("HUD shows all three jobs"),
            Record("peak memory in MB"),
        ],
    },
    Benchmark {
        id: "B4",
        request: "Write code by speaking",
        venue: Venue::CiAndOwner,
        requires: &["editor", "dictation script"],
        plan: Plan::Scenario,
        measures: &[
            Time("end of speech to text in the editor"),
            Percent("word error rate against the script"),
            Check("\"that variable\" resolves correctly"),
        ],
    },
    Benchmark {
        id: "B5",
        request: "Interrupt Eileen mid-sentence, then try a backchannel",
        venue: Venue::CiAndOwner,
        requires: &[],
        plan: Plan::Scenario,
        measures: &[
            Time("speech onset to silence"),
            Measure::OwnerCheck("at most 150 ms to silence on the owner's PC"),
            Check("heard prefix is correct"),
            Check("speech resumes after the backchannel"),
        ],
    },
    Benchmark {
        id: "B6",
        request: "\"What's the best place to eat near me\" followed by \"closer\"",
        venue: Venue::Owner,
        requires: &["network", "location set by voice"],
        plan: Plan::Scenario,
        measures: &[
            Time("fast answer start"),
            Check("no unsourced current facts in the fast answer"),
            Time("deep worker start"),
            Record("pooled or cold start and admission rule"),
            Measure::DeepAnswerP50 { pooled_s: 40, cold_s: 120 },
            Record("spoken length and HUD content"),
            Check("the cached answer to \"closer\" applies the new preference"),
        ],
    },
    Benchmark {
        id: "B7",
        request: "Dictate into a field",
        venue: Venue::CiAndOwner,
        requires: &[],
        plan: Plan::Scenario,
        measures: &[
            Time("key release to text in the field"),
            Percent("filler removal accuracy"),
            Percent("self-correction accuracy"),
        ],
    },
    Benchmark {
        id: "B8",
        request: "Repeat the Resolve edit with learning off and on",
        venue: Venue::Owner,
        requires: RESOLVE,
        plan: Plan::LearningPairs(&[("15:30", "right"), ("42:10", "left"), ("1:02:10", "largest")]),
        measures: &[Time("total"), Count("tokens"), Count("worker turns"), Check("success")],
    },
    Benchmark {
        id: "B8-curve",
        request: "Repeat a YouTube play-at request outside the built-in grammar",
        venue: Venue::OwnerNightly,
        requires: &["--test-harness", "throwaway data directory"],
        plan: Plan::LearningCurve { runs: 12 },
        measures: &[
            Record("skill level by run"),
            Count("model turns"),
            Count("tokens"),
            Time("total"),
            Check("success"),
            Record("handoff"),
        ],
    },
    Benchmark {
        id: "B9",
        request: "\"Open Premiere\", \"pause\", \"snap this to the left half\", then \
                  \"get Premiere up for me\" twice",
        venue: Venue::CiAndOwner,
        requires: &[],
        plan: Plan::Scenario,
        measures: &[
            Time("end of speech to effect on the fast path"),
            Time("first paraphrase through the brain's act tools"),
            Time("exact repeat on the fast path"),
        ],
    },
    Benchmark {
        id: "B10",
        request: "Benchmark the brain on the resolver golden cases and interruptions mid-answer",
        venue: Venue::Owner,
        requires: &[],
        plan: Plan::Brain { turns: 20 },
        measures: &[
            Record("backend and resolved model id"),
            Time("first spoken word (p50 and p95)"),
            Percent("correct actions"),
            Check("speech stops on interruption"),
            Check("heard prefix is correct"),
            Check("the new turn is merged"),
        ],
    },
];

/// List the suite from its definitions alone. A requirement describes the target PC,
/// which may differ from the machine printing the list.
pub(crate) fn list(out: &mut dyn Write, ci_only: bool) -> io::Result<()> {
    for bench in CATALOGUE {
        if ci_only && bench.venue != Venue::CiAndOwner {
            continue;
        }
        let venue = match bench.venue {
            Venue::CiAndOwner if ci_only => "CI with stubs",
            Venue::CiAndOwner => "CI with stubs and owner's PC with real Claude",
            Venue::Owner => "owner's PC",
            Venue::OwnerNightly => "owner's nightly run",
            Venue::Fleet => "fleet",
        };
        writeln!(out, "{}  {}", bench.id, bench.request)?;
        writeln!(out, "    Where     {venue}")?;
        if !bench.requires.is_empty() {
            writeln!(out, "    Requires  {}", bench.requires.join(", "))?;
        }
        bench.plan.describe(out)?;
        for measure in bench.measures {
            match measure {
                Time(phase) => writeln!(out, "    Time (ms) {phase}")?,
                Count(name) => writeln!(out, "    Count     {name}")?,
                Percent(name) => writeln!(out, "    Percent   {name}")?,
                Measure::OwnerCheck(_) if ci_only => {}
                Check(what) | Measure::OwnerCheck(what) => writeln!(out, "    Check     {what}")?,
                Record(what) => writeln!(out, "    Record    {what}")?,
                Measure::SharpnessGain { min_pct } => {
                    writeln!(out, "    Check     sharpness gain of at least {min_pct} percent")?;
                }
                Measure::DeepAnswerP50 { pooled_s, cold_s } => {
                    writeln!(out, "    Time (ms) deep answer arrival")?;
                    writeln!(out, "    Targets   p50 of {pooled_s} s pooled and {cold_s} s cold")?;
                }
            }
        }
        writeln!(out)?;
    }
    Ok(())
}

impl Plan {
    fn describe(self, out: &mut dyn Write) -> io::Result<()> {
        match self {
            Self::Scenario => return Ok(()),
            Self::Brain { turns } => {
                return writeln!(out, "    Plan      {turns} scripted turns per backend and model");
            }
            Self::LearningPairs(slots) => {
                writeln!(out, "    Plan      Alternate learning off and on for each pair")?;
                writeln!(out, "    Data      Start fresh when off, reuse the skill store when on")?;
                for (time, face) in slots {
                    writeln!(out, "    Pair      {time}, {face}")?;
                }
                writeln!(out, "    Review    The owner answers before the next run")?;
                writeln!(
                    out,
                    "    Check     Learned runs take less time, fewer tokens and fewer worker turns"
                )?;
            }
            Self::LearningCurve { runs } => {
                writeln!(
                    out,
                    "    Plan      {runs} runs with scripted review and level 3 answers"
                )?;
                writeln!(out, "    Safety    Deny tier 2 requests automatically")?;
                writeln!(
                    out,
                    "    Check     Run 2 tests the recipe in shadow, runs 3 to 5 replay it"
                )?;
                writeln!(out, "    Check     No model from run 6 onwards")?;
            }
        }
        writeln!(out, "    Setup     Empty notes hub with vendor memory off")?;
        writeln!(out, "    Variant   Repeat with notes on")?;
        writeln!(out, "    Record    notes written per run in the receipts for that variant")?;
        writeln!(
            out,
            "    Wait      After each learned run, learn.verdict then \
                           eileen skills distill --job <id> --wait"
        )?;
        writeln!(out, "    Stop      Deferral or a 10-minute timeout invalidates the run")?;
        writeln!(out, "    Check     The first learned run must draft a skill")?;
        writeln!(out, "    Check     Later runs allow StatsOnly, TooShort or a new draft")
    }
}

#[cfg(test)]
mod tests {
    use super::{Benchmark, CATALOGUE, Measure, Plan, Venue};

    fn benchmark(id: &str) -> &'static Benchmark {
        CATALOGUE.iter().find(|bench| bench.id == id).expect("benchmark defined")
    }

    #[test]
    fn catalogue_covers_each_timed_request_once() {
        let ids: Vec<_> = CATALOGUE.iter().map(|bench| bench.id).collect();
        assert_eq!(ids, ["B1", "B2", "B3", "B4", "B5", "B6", "B7", "B8", "B8-curve", "B9", "B10"]);
        for bench in CATALOGUE {
            assert!(!bench.request.is_empty(), "{} needs a request", bench.id);
            assert!(
                bench.measures.iter().any(|m| matches!(m, Measure::Time(_))),
                "{} needs a timed phase",
                bench.id
            );
        }
    }

    #[test]
    fn image_edits_need_a_measured_gain_and_confirmation() {
        for id in ["B1", "B2"] {
            let bench = benchmark(id);
            assert!(bench.measures.contains(&Measure::SharpnessGain { min_pct: 15 }), "{id}");
            assert!(bench.measures.contains(&Measure::Check("owner confirms the result")), "{id}");
        }
        assert_eq!(benchmark("B2").requires, ["photoshop"]);
        assert!(benchmark("B1").requires.contains(&"hot spare off"), "B1 setup");
    }

    #[test]
    fn deep_answer_targets_depend_on_worker_start() {
        let measures = benchmark("B6").measures;
        assert!(
            measures.contains(&Measure::DeepAnswerP50 { pooled_s: 40, cold_s: 120 }),
            "a cold start has its own median target"
        );
    }

    #[test]
    fn learning_pairs_use_new_slots_and_the_curve_runs_unattended() {
        assert_eq!(
            benchmark("B8").plan,
            Plan::LearningPairs(&[("15:30", "right"), ("42:10", "left"), ("1:02:10", "largest")])
        );
        let curve = benchmark("B8-curve");
        assert_eq!(curve.plan, Plan::LearningCurve { runs: 12 });
        assert_eq!(curve.venue, Venue::OwnerNightly);
        assert!(curve.requires.contains(&"--test-harness"), "scripted answers need the harness");
        assert!(!benchmark("B8").requires.contains(&"--test-harness"), "the owner answers B8");
    }
}
