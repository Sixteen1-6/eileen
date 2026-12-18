//! The suite on `FileMachineIdentity` (`eileen_platform::machine`, WP0's, #73 and D74), which
//! serves the trait on Linux, over a root of each test's own in place of `/`. The stage writes the
//! id into `etc/machine-id` as systemd does, 32 lower-case hex digits and a newline, and spoils
//! the store by putting a folder in the file's place, which every read fails on with
//! `IsADirectory`, root's too: a file's mode would stop no read of root's.
//!
//! Two more checks follow the suite's cases, each named as a Linux property: they are what
//! `FileMachineIdentity` does, not rules of the trait, whose doc leaves both open (CS17). An id
//! comes back in `normalise_os_id`'s form, whatever form a file holds it in, and a machine with no
//! usable id in either file answers `Ok(None)`. The ids here are the stage's own, not a machine's,
//! so a failure may show them; the live read of this machine's (`it::live`) shows none.

use std::fs;
use std::path::Path;

use eileen_platform::MachineIdentity;
use eileen_platform::machine::{FileMachineIdentity, normalise_os_id};

use super::suite::{self, IdentityStage};
use super::verdict::{Lacks, Verdict};

/// The two files under the stage's root.
const PRIMARY: &str = FileMachineIdentity::PRIMARY;
const FALLBACK: &str = FileMachineIdentity::FALLBACK;

/// The id the stage holds, in `normalise_os_id`'s form.
const ID: &str = "0123456789abcdef0123456789abcdef";

/// `FileMachineIdentity` over a root of the test's own, removed when the stage drops.
#[derive(Debug)]
struct OnARoot {
    identity: FileMachineIdentity,
}

impl OnARoot {
    /// A stage with an empty root for the test `test`: neither file is there.
    fn new(test: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("conformance-identity").join(test);
        let _ignored = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Self { identity: FileMachineIdentity { root } }
    }

    /// Writes `text` to the file `rel` under the root, making the folders above it.
    fn write(&self, rel: &str, text: &str) {
        let path = self.identity.root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// Removes both files, should they be there.
    fn clear(&self) {
        for rel in [PRIMARY, FALLBACK] {
            let _ignored = fs::remove_file(self.identity.root.join(rel));
        }
    }

    /// What a read answers, which must not be an error.
    fn read(&self) -> Option<String> {
        self.identity.os_machine_id().unwrap()
    }
}

impl Drop for OnARoot {
    fn drop(&mut self) {
        let _ignored = fs::remove_dir_all(&self.identity.root);
    }
}

impl IdentityStage for OnARoot {
    type Identity = FileMachineIdentity;

    fn identity(&self) -> &FileMachineIdentity {
        &self.identity
    }

    fn holds_an_id(&mut self) -> Result<(), Lacks> {
        self.write(PRIMARY, &format!("{ID}\n"));
        Ok(())
    }

    fn store_unreadable(&mut self) -> Result<(), Lacks> {
        let path = self.identity.root.join(PRIMARY);
        let _ignored = fs::remove_file(&path);
        fs::create_dir_all(&path).unwrap();
        Ok(())
    }
}

#[test]
fn every_read_gives_the_same_id() {
    let mut stage = OnARoot::new("same_id");
    let verdict = suite::every_read_gives_the_same_id(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "etc/machine-id, read afresh each time");
}

#[test]
fn an_unreadable_store_answers_an_error_never_none() {
    let mut stage = OnARoot::new("unreadable_store");
    let verdict = suite::an_unreadable_store_answers_an_error_never_none(&mut stage);
    assert_eq!(verdict, Verdict::Kept, "a folder at etc/machine-id answers an io error");
}

/// A Linux property of `FileMachineIdentity`, not a rule of the trait (CS17): the id comes back in
/// `normalise_os_id`'s form, lower-case hex digits alone, whether the file holds it as systemd
/// writes it, in upper case, with spaces around it or in Windows' GUID form, and from either file.
#[test]
fn linux_property_an_id_comes_back_in_normalise_os_ids_form() {
    let stage = OnARoot::new("normalised_form");
    let forms = [
        format!("{ID}\n"),
        format!("{}\n", ID.to_ascii_uppercase()),
        format!("  {ID}  \n"),
        "{01234567-89AB-CDEF-0123-456789ABCDEF}\n".to_owned(),
    ];
    // Where the id is, and what the first file holds when the id is in the fallback.
    let places = [(PRIMARY, None), (FALLBACK, None), (FALLBACK, Some("uninitialized\n"))];
    for form in &forms {
        for (rel, first) in places {
            stage.clear();
            stage.write(rel, form);
            if let Some(unusable) = first {
                stage.write(PRIMARY, unusable);
            }
            let id = stage.read();
            let what = match first {
                Some(unusable) => format!("{form:?} in {rel}, {unusable:?} in {PRIMARY}"),
                None => format!("{form:?} in {rel} alone"),
            };
            assert_eq!(id.as_deref(), Some(ID), "{what}");
            let id = id.unwrap();
            assert_eq!(normalise_os_id(&id).as_deref(), Some(id.as_str()), "{what}: normalised");
        }
    }
}

/// A Linux property of `FileMachineIdentity`, not a rule of the trait (CS17): a machine with no
/// usable id answers `Ok(None)`, where both files are missing, and where what they hold is
/// `uninitialized` (machine-id(5): a system whose first boot has not completed), empty (its form
/// for an image made to run on many machines) or all zeros, in either file or in both.
#[test]
fn linux_property_no_usable_id_answers_none() {
    let stage = OnARoot::new("no_usable_id");
    assert_eq!(stage.read(), None, "both files missing");
    let places: [&[&str]; 3] = [&[PRIMARY], &[FALLBACK], &[PRIMARY, FALLBACK]];
    for unusable in ["uninitialized\n", "", "00000000000000000000000000000000\n"] {
        for place in places {
            stage.clear();
            for rel in place {
                stage.write(rel, unusable);
            }
            assert_eq!(stage.read(), None, "{unusable:?} in {place:?}, nothing else");
        }
    }
}
