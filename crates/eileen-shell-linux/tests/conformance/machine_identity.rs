//! The conformance suite of `MachineIdentity` (BUILD.md sections 3.3.1 and 3.4, owner answer 6;
//! docs/LINUX.md section 6): one case per rule of the trait's doc, "The id, or `None` when the OS
//! has no usable one", each named after its rule and citing its source, generic over the trait and
//! run on an [`IdentityStage`], the place it runs in. It names no type of any one OS and takes and
//! gives plain data, so it moves to `eileen-platform` unchanged, for every implementation to run.
//!
//! The doc says neither what form an id takes nor which ids are unusable (CS17 in
//! docs/wp/WP10-linux.md), so no case asks either. No case writes an id into its verdict: on a
//! real machine the id is the machine's own, and only its hash with the install id leaves the PC.

use eileen_platform::MachineIdentity;

use super::verdict::{Lacks, Verdict, check, failed, verdict};

/// Where a case runs: the implementation, and the store its OS keeps the machine id in, which the
/// stage fills as an install does and spoils as a broken system would.
pub trait IdentityStage {
    /// The implementation under test.
    type Identity: MachineIdentity;

    /// The implementation.
    fn identity(&self) -> &Self::Identity;

    /// The OS holds a usable machine id, as an installed system does.
    fn holds_an_id(&mut self) -> Result<(), Lacks>;

    /// The store of the id is there but cannot be read, so whether the OS has a usable id is not
    /// known.
    fn store_unreadable(&mut self) -> Result<(), Lacks>;
}

/// How many reads the steady id case makes.
const READS: usize = 3;

/// The trait's doc: "The OS's own machine id", which "The runtime hashes ... with the install id
/// at every start", where BUILD.md 3.3.1's `MachineHash` has "The same value ... in every result,
/// benchmark line, voice consent record and saved scenario from that install". With a usable id
/// held, every read answers an id, and the same one.
pub fn every_read_gives_the_same_id<S: IdentityStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        stage.holds_an_id()?;
        let first = read_an_id(stage, "the first read")?;
        for read in 2..=READS {
            let again = stage.identity().os_machine_id().map_err(failed("os_machine_id"))?;
            check(again.as_ref() == Some(&first), || match again {
                Some(_) => format!("read {read} gave an id other than the first read's"),
                None => format!("read {read} answered None where the first gave an id"),
            })?;
        }
        Ok(())
    })
}

/// The trait's doc: "The id, or `None` when the OS has no usable one". A store that cannot be read
/// does not show that the OS has none, and `None` gives the install-id-only hash
/// (`eileen_platform::machine::machine_hash`), so a read that took it for none would change the
/// machine's hash silently. With an id held and then its store unreadable, the read answers an
/// error, which the runtime reports.
pub fn an_unreadable_store_answers_an_error_never_none<S: IdentityStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        stage.holds_an_id()?;
        read_an_id(stage, "the read before the store became unreadable")?;
        stage.store_unreadable()?;
        let read = stage.identity().os_machine_id();
        check(read.is_err(), || {
            let answer = if matches!(read, Ok(None)) { "None" } else { "an id" };
            format!("a store that cannot be read answered {answer}, not an error")
        })
    })
}

/// The id a read answers on a stage that holds one, which `None` or an error breaks.
fn read_an_id<S: IdentityStage>(stage: &S, read: &str) -> Result<String, Verdict> {
    let id = stage.identity().os_machine_id().map_err(failed("os_machine_id"))?;
    id.ok_or_else(|| Verdict::Broken(format!("{read} answered None on a machine that holds an id")))
}
