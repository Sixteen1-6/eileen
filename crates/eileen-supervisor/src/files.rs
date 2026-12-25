//! How many files this process may have open at once ([`allow_enough`]), where every pipe and every
//! connection counts as one. macOS gives a program 256, unless whoever started it says otherwise,
//! and the servers of one Eileen may hold more than that by their own limits: 64 callers of the
//! hooks and 80 on each pipe. Without a place for one more, a connection ends as it is accepted
//! and no child can start.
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

/// Lets this process have as many files open as `select` can wait for, 1024, where it may have
/// fewer and the system allows it. What it starts from then on gets the same. Windows has no such
/// limit.
///
/// # Errors
///
/// The system's, when it refuses. The process goes on as it was.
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

        match raised(getrlimit(Resource::Nofile)) {
            Some(limit) => Ok(setrlimit(Resource::Nofile, limit)?),
            None => Ok(()),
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
    /// One more than the highest descriptor `select` takes.
    const ENOUGH: u64 = 1024;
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
        allow_enough().unwrap();
        let most = before.maximum.map_or(1024, |maximum| maximum.min(1024));
        let after = getrlimit(Resource::Nofile);
        assert_eq!(after, Rlimit { current: Some(most), ..before });
        allow_enough().unwrap();
        assert_eq!(getrlimit(Resource::Nofile), after);
    }
}
