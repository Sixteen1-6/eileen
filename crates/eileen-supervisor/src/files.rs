//! How many files this process may have open at once ([`allow_enough`]), where every pipe and every
//! connection counts as one. macOS gives a program 256, unless whoever started it says otherwise.
//! By their own limits the servers of one Eileen may hold 224 (64 callers of the hooks, 80 on each
//! of two pipes), each child takes three pipes more, and a Mesh node may have 128 strangers at its
//! port. Without a place for one more, a connection ends as it is accepted and no child can start.
//!
//! # Prior art
//!
//! Read on 2026-12-24: Go
//! ([d202d3e](https://github.com/golang/go/tree/d202d3e015894fd6c6157e661238197cd142d12c),
//! `src/syscall/rlimit.go` and `exec_libc2.go`) and Node.js
//! ([da77de9](https://github.com/nodejs/node/tree/da77de94bdbc8a194cd7099b174af6d15cab2691),
//! `src/node.cc`).
//!
//! - Taken: a program raises its own limit as it starts (both), and does without where the system
//!   refuses.
//! - Better here: both go as far up as the system lets them, so Go has to give each child the old
//!   limit back, for programs that wait with `select`, which takes no descriptor above 1023. This
//!   stops there, so a child is no worse off for what it gets from Eileen.

use std::io;

/// One more than the highest descriptor `select` takes.
#[cfg(any(target_os = "linux", target_os = "macos"))]
const ENOUGH: u64 = 1024;

/// Lets this process have as many files open as `select` can wait for, 1024, where it may have
/// fewer and the system allows it. What it starts from then on gets the same. Windows has no such
/// limit.
///
/// # Errors
///
/// The system's, when it refuses, and when it allows fewer at the most, of which the process then
/// has all. Either way it can go on.
#[cfg_attr(
    not(any(target_os = "linux", target_os = "macos")),
    expect(
        clippy::missing_const_for_fn,
        clippy::unnecessary_wraps,
        reason = "the signature is the one of Linux and macOS; elsewhere nothing is raised"
    )
)]
pub fn allow_enough() -> io::Result<()> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use rustix::process::{Resource, getrlimit, setrlimit};

        let limit = getrlimit(Resource::Nofile);
        if let Some(raised) = raised(limit) {
            setrlimit(Resource::Nofile, raised)?;
        }
        match limit.maximum {
            Some(most) if most < ENOUGH => {
                Err(io::Error::other(format!("the system allows no more than {most}")))
            }
            _ => Ok(()),
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        Ok(())
    }
}

/// The limit in place of `limit`, when that allows too few. `None` in it means no limit.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn raised(limit: rustix::process::Rlimit) -> Option<rustix::process::Rlimit> {
    let most = limit.maximum.map_or(ENOUGH, |maximum| maximum.min(ENOUGH));
    let few = limit.current.is_some_and(|current| current < most);
    few.then_some(rustix::process::Rlimit { current: Some(most), ..limit })
}

#[cfg(test)]
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod tests {
    use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};

    use super::{allow_enough, raised};

    #[test]
    fn a_limit_goes_up_to_what_select_takes_and_never_down() {
        let limit = |current, maximum| Rlimit { current, maximum };
        for (before, after) in [
            (limit(Some(256), None), Some(limit(Some(1024), None))),
            (limit(Some(256), Some(4096)), Some(limit(Some(1024), Some(4096)))),
            (limit(Some(256), Some(512)), Some(limit(Some(512), Some(512)))),
            (limit(Some(512), Some(512)), None),
            (limit(Some(1024), None), None),
            (limit(Some(65536), Some(65536)), None),
            (limit(None, None), None),
        ] {
            assert_eq!(raised(before), after, "{before:?}");
        }
    }

    /// The system's own answer. Each test has a process of its own, so no other one sees it.
    #[test]
    fn a_process_that_may_have_few_files_open_may_have_enough_afterwards() {
        let before = getrlimit(Resource::Nofile);
        setrlimit(Resource::Nofile, Rlimit { current: Some(256), ..before }).unwrap();
        let most = before.maximum.map_or(1024, |maximum| maximum.min(1024));
        for _ in 0..2 {
            assert_eq!(allow_enough().is_ok(), most == 1024);
            let after = getrlimit(Resource::Nofile);
            assert_eq!(after, Rlimit { current: Some(most), ..before });
        }
    }

    #[test]
    fn a_process_that_may_never_have_enough_takes_all_it_may_and_says_how_many() {
        let few = Rlimit { current: Some(256), maximum: Some(512) };
        setrlimit(Resource::Nofile, few).unwrap();
        let said = allow_enough().unwrap_err().to_string();
        assert_eq!(said, "the system allows no more than 512");
        assert_eq!(getrlimit(Resource::Nofile), Rlimit { current: Some(512), ..few });
    }
}
