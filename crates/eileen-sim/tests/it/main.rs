//! Integration tests of `eileen-sim`: one test per pull request seed and profile, every stored
//! regression, the `sim` fuzz target's seed corpus, the world's PC, fault points and stalling
//! brain, the HUD's process, slice S1's flows through the minimal core, many jobs side by side (a
//! fan-out and a reroute among them), barge-in's timing and heard prefix, follow-ups that were not
//! for Eileen, speech without the name, handoffs to screen drivers, outside agents in every state
//! of a few scenes and in seeded runs, and the exhaustive enumeration of turn-taking. Each module
//! is `cfg(test)`, so clippy holds it to the test rules.

#[cfg(test)]
mod addressee;
#[cfg(test)]
mod barge_in;
#[cfg(test)]
mod calls;
#[cfg(test)]
mod fuzz_corpus;
#[cfg(test)]
mod guest;
#[cfg(test)]
mod handoff;
#[cfg(test)]
mod hud;
#[cfg(test)]
mod jobs;
#[cfg(test)]
mod pr_seeds;
#[cfg(test)]
mod regressions;
#[cfg(test)]
mod slice;
#[cfg(test)]
mod turn;
#[cfg(test)]
mod unnamed;
#[cfg(test)]
mod world;
