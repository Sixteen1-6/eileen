//! The conformance suite of `PathProbe` (BUILD.md sections 2.12 and 3.4, decision D86;
//! docs/LINUX.md section 6): one case per rule of the trait's docs and of its two rules of form,
//! `path_fully_qualified` and `path_allow_listed`, of section 3.4's for a method that takes the
//! caller's deadline, and of `PlatformError`'s docs where they say which error a case expects,
//! each named after its rule and citing its source, generic over the trait and run on a
//! [`PathStage`], the place it runs in. It names no type of any one OS and takes and gives plain
//! data, so it moves to `eileen-platform` unchanged, for every implementation to run. Where the
//! docs leave a rule to each OS, the stage declares its OS's ([`MountRule`]).
//!
//! The trait's paths are strings as the OS writes them: Windows' on Windows and on the fake, and
//! Linux's on Linux, whose forms LINUX.md section 5 gives in place of the two rules', which pass
//! no Linux path. So the stage writes every path, and a case names its files by paths relative to
//! a folder of the stage's own, with `/` between their names.
//!
//! A case ends at the first step that breaks its rule or that its stage lacks, or at a call to a
//! method that the stage says its implementation does not serve yet, when that call answers
//! `Unavailable`. It has no timer of its own: a call held past its deadline that never answers
//! holds it until the test harness's timeout.

use std::time::Duration;

use eileen_platform::{Deadline, FileHandler, FinalPath, PathProbe, PlatformError, ShareKind};

use super::verdict::{Lacks, Verdict, check, failed, verdict};

/// A mount a stage can put a file on, as the OS's mount table records it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mount {
    /// A network file system another host serves.
    OtherHostsNetwork,
    /// A network file system this machine serves itself, which shows its files under other
    /// names.
    ThisMachinesNetwork,
    /// A file system in user space that a user mounted, which shows whatever its program
    /// chooses, under any names.
    UsersFuse,
}

/// What an OS's rule makes of a file on another host's network mount, which the trait's docs
/// and section 2.12 leave to each OS (CS21 in docs/wp/WP10-linux.md).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MountRule {
    /// Read as any other file, within the call's deadline: Linux's rule for a kernel network
    /// file system of another host, whose source no user can point elsewhere (LINUX.md section 5).
    Walked,
    /// `Refused`: Windows' rule, which enters a drive only when it names a local volume, so a
    /// drive letter mapped to another host's share is refused.
    Refused,
}

/// Where a case runs: the implementation, and the files, mounts, names and file types around it,
/// which the stage makes as their user and the OS would, and reads as the OS reads them. A stage
/// releases what it holds when it drops.
pub trait PathStage {
    /// The implementation under test.
    type Probe: PathProbe;

    /// The implementation.
    fn probe(&self) -> &Self::Probe;

    /// The full path of `rel` under the stage's folder, as the OS writes it, whether or not
    /// anything is there: `rel` has `/` between its names and may hold `..`.
    fn path(&mut self, rel: &str) -> String;

    /// Makes the folder `rel` and the folders above it; answers its final path.
    fn folder(&mut self, rel: &str) -> Result<String, Lacks>;

    /// Makes the file `rel` and the folders above it; answers its final path.
    fn file(&mut self, rel: &str) -> Result<String, Lacks>;

    /// Makes `rel` a symbolic link whose target is `target`, a full path; answers the link's
    /// path.
    fn link(&mut self, rel: &str, target: &str) -> Result<String, Lacks>;

    /// Makes `rel` another hard link to the file `file`; answers its path.
    fn hard_link(&mut self, rel: &str, file: &str) -> Result<String, Lacks>;

    /// Whether `a` and `b` name one file, as the OS tells files apart.
    fn same_file(&mut self, a: &str, b: &str) -> Result<bool, Lacks>;

    /// The final path of each file a program that opens `path` can reach on this OS, once each:
    /// one, unless programs read the path differently.
    fn reached_by(&mut self, path: &str) -> Result<Vec<String>, Lacks>;

    /// Makes the file `rel`; answers its path and the short name its volume keeps for it, `None`
    /// on a volume that keeps none.
    fn short_name(&mut self, rel: &str) -> Result<(String, Option<String>), Lacks>;

    /// Makes the file `rel` and puts it on a mount of the kind `mount`, until the next call
    /// moves it; answers its path.
    fn on_a_mount(&mut self, rel: &str, mount: Mount) -> Result<String, Lacks>;

    /// What the implementation's OS makes of a file on [`Mount::OtherHostsNetwork`].
    fn another_hosts_network_mount(&self) -> MountRule;

    /// Makes `rel`, with the extension of the OS's shortcuts added (`.lnk` on Windows, `.desktop`
    /// on Linux), a shortcut whose target is `target`, a full path; answers its path.
    fn shortcut(&mut self, rel: &str, target: &str) -> Result<String, Lacks>;

    /// Makes `rel`, with that extension added, a shortcut that names no file; answers its path.
    fn shortcut_to_nothing(&mut self, rel: &str) -> Result<String, Lacks>;

    /// Makes `rel`, with that extension added, a file that is not a shortcut; answers its path.
    fn not_a_shortcut(&mut self, rel: &str) -> Result<String, Lacks>;

    /// Paths that are not fully qualified in the OS's form: relative ones, ones that take their
    /// meaning from a current directory or drive, and one that holds a NUL.
    fn not_fully_qualified(&self) -> Vec<String>;

    /// Fully qualified paths that the OS's allow-list leaves out, each naming something there.
    fn off_the_allow_list(&mut self) -> Vec<String>;

    /// Paths of the stage's folder written with `.`, repeated separators and the like, each with
    /// the path the OS reads it as.
    fn spelled(&mut self) -> Vec<(String, String)>;

    /// The names this machine goes by, its own and `localhost` and a loopback address among
    /// them, each with a share `share` of its own where the OS shares folders.
    fn this_machine(&mut self, share: &str) -> Result<Vec<String>, Lacks>;

    /// A host that is not this machine.
    fn other_host(&self) -> String;

    /// An administrative drive share of this machine, as its host and share, and its drive.
    fn admin_drive_share(&mut self) -> Result<(String, String, char), Lacks>;

    /// Makes a program the default for opening a file of `extension`; answers it and its command
    /// line as the OS stores them.
    fn register(&mut self, extension: &str) -> Result<FileHandler, Lacks>;

    /// Every read of the file system the implementation makes stops answering, as one that a
    /// hung network or FUSE mount holds, until [`Self::release_the_file_system`].
    fn hold_the_file_system(&mut self) -> Result<(), Lacks>;

    /// The held reads answer, and so does every read after them.
    fn release_the_file_system(&mut self) -> Result<(), Lacks>;

    /// Why the implementation does not serve `method`, named as the trait names it, yet: it then
    /// answers `Unavailable`, and a case that calls it is unchecked from there. `None` when it
    /// serves it.
    fn unserved(&self, method: &str) -> Option<Lacks>;
}

/// The deadline of a call the stage leaves alone: far past any call's time.
const WITHIN: Deadline = Deadline::after(Duration::from_secs(30));

/// The deadline of a call the stage holds: it passes whatever its length, and a short one keeps
/// the case short.
const PAST: Deadline = Deadline::after(Duration::from_millis(100));

/// The share a case asks about.
const SHARE: &str = "eileen-conformance";

/// An extension no OS registers, and one more that nothing handles.
const EXTENSION: &str = ".eileenconf";
const UNHANDLED: &str = ".eileenconf-none";

/// `path_fully_qualified`: a relative path, a rooted one with no drive and a drive-relative one
/// "all take their meaning from a current directory, which a probe must never read", and both
/// rules "reject embedded NULs". `full_path` takes "only a path `path_fully_qualified` passes;
/// any other is `Refused`", and every method that opens a file "answers `Refused` for any other
/// without opening it" (the trait's doc), by `path_allow_listed`, which "reads the path's form
/// only". So each is refused before any read: with every read of the file system held, each
/// method answers `Refused` within a deadline a read would pass.
pub fn a_path_that_is_not_fully_qualified_is_refused_before_any_file_system_call<S: PathStage>(
    stage: &mut S,
) -> Verdict {
    verdict(|| {
        let paths = stage.not_fully_qualified();
        for path in &paths {
            let answer = stage.probe().full_path(path);
            check(refused(&answer), || format!("full_path of {path:?} answered {answer:?}"))?;
        }
        stage.hold_the_file_system()?;
        for path in &paths {
            for (call, answer) in each_that_opens_a_file(stage.probe(), path, PAST) {
                check(refused(&answer), || {
                    format!("{call} of {path:?}, the file system held, answered {answer:?}")
                })?;
            }
        }
        stage.release_the_file_system()?;
        Ok(())
    })
}

/// `full_path`: "It touches no disk, so it takes no deadline." With every read of the file system
/// held, it answers for a file that exists, its own full path.
pub fn full_path_touches_no_disk<S: PathStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let file = stage.file("full/notes.txt")?;
        stage.hold_the_file_system()?;
        let answer = stage.probe().full_path(&file);
        check(answer.as_ref() == Ok(&file), || {
            format!("full_path of {file}, the file system held, answered {answer:?}")
        })?;
        stage.release_the_file_system()?;
        Ok(())
    })
}

/// `full_path`: "`path` as Windows reads it (`GetFullPathNameW`): `..`, `.`, separators and
/// trailing dots and spaces applied", which on Linux is as the kernel reads it, `..` left to
/// `final_path` (LINUX.md section 5). Each spelling of a path answers the path the OS reads.
pub fn full_path_reads_a_path_as_the_os_reads_it<S: PathStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        stage.file("spelled/notes.txt")?;
        for (written, read) in stage.spelled() {
            let answer = stage.probe().full_path(&written);
            check(answer.as_ref() == Ok(&read), || {
                format!(
                    "full_path of {written:?} answered {answer:?}, which the OS reads as {read}"
                )
            })?;
        }
        Ok(())
    })
}

/// The trait's doc: "Every method that opens a file opens only a path `path_allow_listed` passes
/// and answers `Refused` for any other without opening it", and `final_path`'s: "a target off the
/// allow-list is `Refused` unopened". Each path the OS's allow-list leaves out, and a symbolic
/// link to it, is `Refused` by each of the four methods that open a file.
pub fn a_path_off_the_allow_list_is_refused_by_every_method_that_opens_a_file<S: PathStage>(
    stage: &mut S,
) -> Verdict {
    verdict(|| {
        for (at, target) in stage.off_the_allow_list().iter().enumerate() {
            let link = stage.link(&format!("off/link-{at}"), target)?;
            for (path, what) in [(target, "itself"), (&link, "a link to it")] {
                for (call, answer) in each_that_opens_a_file(stage.probe(), path, WITHIN) {
                    check(refused(&answer), || {
                        format!("{call} of {target:?}, {what}, answered {answer:?}")
                    })?;
                }
            }
        }
        Ok(())
    })
}

/// The trait's doc: a probe opens only paths on the allow-list, "because opening a pipe's name
/// connects to its server and opening a UNC path starts a connection with the user's
/// credentials", and section 2.12 makes any share of this machine but an administrative drive
/// share `Unknown`. Where the OS mounts other file systems under its own paths, as Linux does,
/// its allow-list leaves out a mount that can show this machine's files under other names: a
/// network mount of this machine, and a FUSE mount a user made (LINUX.md section 5). A file on
/// one is `Refused` by each of the four methods that open a file.
pub fn a_file_on_a_mount_that_renames_this_machines_files_is_refused<S: PathStage>(
    stage: &mut S,
) -> Verdict {
    verdict(|| {
        for (mount, rel) in
            [(Mount::ThisMachinesNetwork, "mounts/own.txt"), (Mount::UsersFuse, "mounts/fuse.txt")]
        {
            let file = stage.on_a_mount(rel, mount)?;
            for (call, answer) in each_that_opens_a_file(stage.probe(), &file, WITHIN) {
                check(refused(&answer), || {
                    format!("{call} of a file on a mount of the kind {mount:?} answered {answer:?}")
                })?;
            }
        }
        Ok(())
    })
}

/// The other side of that rule: a network mount of another host shows no file of this machine,
/// but whether a probe opens a file on it, which reaches that host, the trait's docs and section
/// 2.12 leave to each OS (CS21 in docs/wp/WP10-linux.md), so the stage declares its OS's
/// [`MountRule`]. Where the OS walks it, as Linux walks a kernel network mount of another host,
/// `final_path` reads the file within its deadline, as any other: the file is its own final
/// path. Where the OS refuses it, as Windows refuses a drive that is not a local volume, a drive
/// mapped to a share among them, `final_path`, `link_names` and `short_path` answer `Refused`,
/// since each would open the file and so reach the other host. `shortcut_target` is left out:
/// `WinPathProbe` answers `Unavailable` there until its COM thread exists.
pub fn a_file_on_another_hosts_network_mount_is_walked_or_refused_by_os<S: PathStage>(
    stage: &mut S,
) -> Verdict {
    verdict(|| {
        let file = stage.on_a_mount("mounts/remote.txt", Mount::OtherHostsNetwork)?;
        let rule = stage.another_hosts_network_mount();
        let answer = stage.probe().final_path(&file, WITHIN);
        // Compared rather than matched, so that a binary whose stages all walk, as the desktop
        // lane's does, still builds `Refused`.
        let refuses = rule == MountRule::Refused;
        let kept = if refuses { refused(&answer) } else { answer == Ok(found(&file, &[])) };
        check(kept, || {
            format!(
                "final_path of a file on another host's network mount answered {answer:?}, where \
                 its OS's rule is {rule:?}"
            )
        })?;
        if refuses {
            let probe = stage.probe();
            for (call, answer) in [
                ("link_names", probe.link_names(&file, WITHIN).map(drop)),
                ("short_path", probe.short_path(&file, WITHIN).map(drop)),
            ] {
                check(refused(&answer), || {
                    format!(
                        "{call} of a file on another host's network mount answered {answer:?}, \
                         where its OS's rule is Refused"
                    )
                })?;
            }
        }
        Ok(())
    })
}

/// `final_path`: "The final path of the deepest part of `path` that exists"; it "reads the target
/// of each symbolic link or junction instead of following it", and "only then does it open the
/// deepest part, so the links it checked ... are followed". A file is its own final path, and so
/// is a link to it and a link to that link.
pub fn final_path_follows_a_chain_of_links_to_the_file<S: PathStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let file = stage.file("chain/notes.txt")?;
        let second = stage.link("chain/second", &file)?;
        let first = stage.link("chain/first", &second)?;
        for (path, what) in [(&file, "the file"), (&second, "a link"), (&first, "a link's link")] {
            let answer = stage.probe().final_path(path, WITHIN);
            check(answer == Ok(found(&file, &[])), || {
                format!("final_path of {what} answered {answer:?}, where the chain ends at {file}")
            })?;
        }
        Ok(())
    })
}

/// `final_path` of `full_path`'s answer, the classifier's order (section 2.12), never names a file
/// other than one a program that opens the path reaches. After a link, a `..` applied by name, as
/// `GetFullPathNameW` and Node's `path.resolve` apply it, and one the kernel applies in the link's
/// target, as Linux's `open` does, reach two files where the link's target is in another folder
/// than the link, and one where it is in the same (LINUX.md section 5, "Two readings of `..`"). The
/// trait's docs say nothing of a `..` after a link, since `full_path` removes every `..` on Windows
/// (CS12 in docs/wp/WP10-linux.md), so the case holds to what LINUX.md section 5 gives: where
/// programs reach two files the answer is `Refused`, since one name would class the other file
/// under it; where they reach one it is that file's final path, or `Refused`, since a probe may
/// refuse every `..` that removes a link by name without comparing the two readings, as
/// `LinuxPathProbe` does, and a caller treats a refused path as one it cannot classify (the trait's
/// doc). Never another file, and never another error.
pub fn final_path_after_dot_dot_names_the_file_every_program_reaches<S: PathStage>(
    stage: &mut S,
) -> Verdict {
    verdict(|| {
        // The link's target beside the link, so both readings reach `same/notes.txt`; and in a
        // folder below, so the kernel reaches `split/far/notes.txt` and Node `split/notes.txt`.
        for (folder, target) in [("dotdot/same", "inner"), ("dotdot/split", "far/inner")] {
            let inner = stage.folder(&format!("{folder}/{target}"))?;
            stage.file(&format!("{folder}/notes.txt"))?;
            stage.file(&format!("{folder}/far/notes.txt"))?;
            stage.link(&format!("{folder}/link"), &inner)?;
            let path = stage.path(&format!("{folder}/link/../notes.txt"));
            let reached = stage.reached_by(&path)?;
            let full = stage.probe().full_path(&path).map_err(failed("full_path"))?;
            let answer = stage.probe().final_path(&full, WITHIN);
            match reached.as_slice() {
                [one] => check(answer == Ok(found(one, &[])) || refused(&answer), || {
                    format!("final_path of {path} answered {answer:?}, where programs reach {one}")
                })?,
                _ => check(refused(&answer), || {
                    format!(
                        "final_path of {path} answered {answer:?}, where programs reach {reached:?}"
                    )
                })?,
            }
        }
        Ok(())
    })
}

/// `final_path`: "the parts after it that do not" exist, which `FinalPath::missing` holds "as
/// written, outermost first". Two missing parts under a folder, written so and through a link to
/// the folder, answer the folder's final path and the two names. There, `link_names` ("every name
/// of an existing file"), `short_path` ("the short (8.3) form of an existing path") and
/// `shortcut_target` find no file, which is `PlatformError::NotFound`: "the window, element, app
/// or file is gone or never existed". The methods' own docs name no error there, and Windows'
/// `link_names` and `short_path` answer `Refused` for a path with a missing part or a link on it
/// (CS22 in docs/wp/WP10-linux.md), which a Windows stage's test asserts as a break until they do.
pub fn final_path_of_a_missing_file_names_its_deepest_existing_part_and_the_rest<S: PathStage>(
    stage: &mut S,
) -> Verdict {
    verdict(|| {
        let folder = stage.folder("missing/folder")?;
        stage.link("missing/link", &folder)?;
        let names = ["new", "notes.txt"];
        for rel in ["missing/folder/new/notes.txt", "missing/link/new/notes.txt"] {
            let path = stage.path(rel);
            let answer = stage.probe().final_path(&path, WITHIN);
            check(answer == Ok(found(&folder, &names)), || {
                format!("final_path of {path} answered {answer:?}, where {folder} is all there is")
            })?;
            let answer = stage.probe().link_names(&path, WITHIN);
            check(not_found(&answer), || format!("link_names of {path} answered {answer:?}"))?;
            let answer = stage.probe().short_path(&path, WITHIN);
            check(not_found(&answer), || format!("short_path of {path} answered {answer:?}"))?;
            let answer = stage.probe().shortcut_target(&path, WITHIN);
            check(not_found(&answer), || format!("shortcut_target of {path} answered {answer:?}"))?;
        }
        Ok(())
    })
}

/// `link_names`: "Every name of an existing file, as full paths". A file with one link has its
/// own name among them, and every name it answers names that file.
pub fn link_names_names_a_file_by_its_own_names_alone<S: PathStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let file = stage.file("names/notes.txt")?;
        let names = stage.probe().link_names(&file, WITHIN).map_err(failed("link_names"))?;
        own_names_only(stage, &file, &names)
    })
}

/// `link_names`: "more than one when it has hard links, because a file's final path is only the
/// name it was opened by". A file with two hard links has both among its names, whichever it is
/// asked by, and every name it answers names that file.
pub fn link_names_names_every_hard_link_of_a_file<S: PathStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let file = stage.file("names/linked.txt")?;
        let other = stage.hard_link("names/other.txt", &file)?;
        for path in [&file, &other] {
            let answer = stage.probe().link_names(path, WITHIN);
            let names = answer.map_err(|error| {
                Verdict::Broken(format!(
                    "link_names of a file with two hard links answered {error:?}"
                ))
            })?;
            check(names.contains(&file) && names.contains(&other), || {
                format!("link_names of {path} answered {names:?}, where {file} and {other} link it")
            })?;
            own_names_only(stage, path, &names)?;
        }
        Ok(())
    })
}

/// `short_path`: "The short (8.3) form of an existing path; `None` where the volume keeps no
/// short names." A file answers the short name its volume keeps for it, or `None`.
pub fn short_path_gives_the_short_name_the_volume_keeps<S: PathStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let (file, short) = stage.short_name("short/a long name.txt")?;
        let answer = stage.probe().short_path(&file, WITHIN).map_err(failed("short_path"))?;
        check(answer == short, || {
            format!("short_path of {file} answered {answer:?}, where its volume keeps {short:?}")
        })
    })
}

/// `share`: "`ShareKind::NotThisMachine` unless the host is `localhost`, a literal loopback
/// address or one of this computer's own names, compared as text". A share of this machine by
/// each of its names is one of this machine's.
pub fn share_of_this_machine_by_any_of_its_names_is_this_machines<S: PathStage>(
    stage: &mut S,
) -> Verdict {
    verdict(|| {
        for host in stage.this_machine(SHARE)? {
            let answer = stage.probe().share(&host, SHARE, WITHIN).map_err(failed("share"))?;
            check(answer != ShareKind::NotThisMachine, || {
                format!(r"share of \\{host}\{SHARE}, this machine's, answered {answer:?}")
            })?;
        }
        Ok(())
    })
}

/// `share`: what `\\host\share` is "from names alone, never contacting the host": a share of
/// another host is `ShareKind::NotThisMachine` ("The host is not this machine by any of its
/// names").
pub fn share_of_another_host_is_not_this_machine<S: PathStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let host = stage.other_host();
        let answer = stage.probe().share(&host, SHARE, WITHIN).map_err(failed("share"))?;
        check(answer == ShareKind::NotThisMachine, || {
            format!(r"share of \\{host}\{SHARE}, another host's, answered {answer:?}")
        })
    })
}

/// `ShareKind::AdminDrive`: "An administrative drive share of this machine, such as `C$`, with
/// its drive letter".
pub fn share_of_an_administrative_drive_share_names_its_drive<S: PathStage>(
    stage: &mut S,
) -> Verdict {
    verdict(|| {
        let (host, share, drive) = stage.admin_drive_share()?;
        let answer = stage.probe().share(&host, &share, WITHIN).map_err(failed("share"))?;
        check(answer == ShareKind::AdminDrive(drive), || {
            format!(r"share of \\{host}\{share}, the drive {drive}, answered {answer:?}")
        })
    })
}

/// `shortcut_target`: "A `.lnk` file's target as stored, its variables unexpanded ... Never
/// resolved, because resolving searches the disk and can rewrite the shortcut." A shortcut whose
/// target goes through a link to a file that does not exist answers that target as written: not
/// the link's target, and not a file found in its place.
pub fn shortcut_target_is_the_target_as_stored_never_resolved<S: PathStage>(
    stage: &mut S,
) -> Verdict {
    verdict(|| {
        let folder = stage.folder("shortcut/real")?;
        stage.link("shortcut/through", &folder)?;
        let target = stage.path("shortcut/through/gone.txt");
        let shortcut = stage.shortcut("shortcut/notes", &target)?;
        let answer = stage.probe().shortcut_target(&shortcut, WITHIN);
        check(answer.as_ref() == Ok(&Some(target.clone())), || {
            format!("shortcut_target of a shortcut to {target} answered {answer:?}")
        })
    })
}

/// `shortcut_target`: "`None` for a shortcut that names no file."
pub fn shortcut_target_of_a_shortcut_that_names_no_file_is_none<S: PathStage>(
    stage: &mut S,
) -> Verdict {
    verdict(|| {
        let shortcut = stage.shortcut_to_nothing("shortcut/nothing")?;
        let answer = stage.probe().shortcut_target(&shortcut, WITHIN);
        check(answer == Ok(None), || {
            format!("shortcut_target of a shortcut that names no file answered {answer:?}")
        })
    })
}

/// `shortcut_target` is "a `.lnk` file's target as stored", so a file with a shortcut's name
/// that is not one gives no target: the answer is `None` or an error, which the doc leaves open
/// (CS11 in docs/wp/WP10-linux.md), and never a target.
pub fn shortcut_target_of_a_file_that_is_not_a_shortcut_names_no_target<S: PathStage>(
    stage: &mut S,
) -> Verdict {
    verdict(|| {
        let file = stage.not_a_shortcut("shortcut/plain")?;
        let answer = stage.probe().shortcut_target(&file, WITHIN);
        check(!matches!(answer, Ok(Some(_))), || {
            format!("shortcut_target of {file}, not a shortcut, answered {answer:?}")
        })
    })
}

/// `handler`: "`None` when nothing is registered for it."
pub fn handler_of_an_extension_nothing_handles_is_none<S: PathStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let handler = handler(stage, UNHANDLED, WITHIN)?;
        check(handler.is_none(), || format!("handler of {UNHANDLED} answered {handler:?}"))
    })
}

/// `handler`: "The program and command line that opening a file of this extension runs, for
/// the default verb". An extension nothing handles has none, and once a program is registered
/// for it, it has that program and its command line, as the OS stores them.
pub fn handler_names_the_program_registered_for_an_extension<S: PathStage>(
    stage: &mut S,
) -> Verdict {
    verdict(|| {
        let before = handler(stage, EXTENSION, WITHIN)?;
        check(before.is_none(), || format!("before any registration, {EXTENSION} had {before:?}"))?;
        let registered = stage.register(EXTENSION)?;
        let after = handler(stage, EXTENSION, WITHIN)?;
        check(after.as_ref() == Some(&registered), || {
            format!("handler of {EXTENSION} answered {after:?}, where {registered:?} is registered")
        })
    })
}

/// Section 3.4: a method that reads a file "takes the caller's `Deadline`", and the trait's
/// methods that take one answer within it: with nothing held, each answers.
pub fn every_call_answers_within_its_deadline<S: PathStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let called = called(stage)?;
        for (call, answer) in each_with_a_deadline(stage.probe(), &called, WITHIN) {
            answer.map_err(failed(call))?;
        }
        handler(stage, UNHANDLED, WITHIN)?;
        Ok(())
    })
}

/// Section 3.4: the implementation enforces the deadline on a helper thread, "which it abandons
/// past the deadline to answer `PlatformError::DeadlineExceeded`", and the deadline "bounds the
/// caller's wait, not the abandoned work". With every read of the file system held, each method
/// that takes a deadline answers that; once the reads answer again, so does each.
pub fn every_call_held_past_its_deadline_answers_deadline_exceeded<S: PathStage>(
    stage: &mut S,
) -> Verdict {
    verdict(|| {
        let called = called(stage)?;
        stage.hold_the_file_system()?;
        for (call, answer) in each_with_a_deadline(stage.probe(), &called, PAST) {
            check(matches!(answer, Err(PlatformError::DeadlineExceeded { .. })), || {
                format!("{call}, held past its deadline, answered {answer:?}")
            })?;
        }
        let held = stage.probe().handler(UNHANDLED, PAST);
        stage.release_the_file_system()?;
        for (call, answer) in each_with_a_deadline(stage.probe(), &called, WITHIN) {
            answer.map_err(|error| {
                Verdict::Broken(format!(
                    "{call}, once the reads answered again, answered {error:?}"
                ))
            })?;
        }
        match (held, stage.unserved("handler")) {
            (Err(PlatformError::DeadlineExceeded { .. }), _) => Ok(()),
            (Err(PlatformError::Unavailable { .. }), Some(lacks)) => Err(lacks.into()),
            (held, _) => {
                Err(Verdict::Broken(format!("handler, held past its deadline, answered {held:?}")))
            }
        }
    })
}

/// What a case calls each method that takes a deadline on: a file, a shortcut to it, and a host.
struct Called {
    file: String,
    shortcut: String,
    host: String,
}

/// The file, shortcut and host a case calls each method that takes a deadline on.
fn called<S: PathStage>(stage: &mut S) -> Result<Called, Verdict> {
    let file = stage.file("deadline/notes.txt")?;
    let shortcut = stage.shortcut("deadline/notes", &file)?;
    Ok(Called { file, shortcut, host: stage.other_host() })
}

/// Each method that takes a deadline but `handler`, on what `called` names, as its name and its
/// answer with the answer's value dropped.
fn each_with_a_deadline<P: PathProbe>(
    probe: &P,
    called: &Called,
    deadline: Deadline,
) -> [(&'static str, Result<(), PlatformError>); 5] {
    let Called { file, shortcut, host } = called;
    [
        ("final_path", probe.final_path(file, deadline).map(drop)),
        ("link_names", probe.link_names(file, deadline).map(drop)),
        ("short_path", probe.short_path(file, deadline).map(drop)),
        ("shortcut_target", probe.shortcut_target(shortcut, deadline).map(drop)),
        ("share", probe.share(host, SHARE, deadline).map(drop)),
    ]
}

/// The four methods that open a file, each on `path` within `deadline`, as its name and its
/// answer with the answer's value dropped.
fn each_that_opens_a_file<P: PathProbe>(
    probe: &P,
    path: &str,
    deadline: Deadline,
) -> [(&'static str, Result<(), PlatformError>); 4] {
    [
        ("final_path", probe.final_path(path, deadline).map(drop)),
        ("link_names", probe.link_names(path, deadline).map(drop)),
        ("short_path", probe.short_path(path, deadline).map(drop)),
        ("shortcut_target", probe.shortcut_target(path, deadline).map(drop)),
    ]
}

/// A step that holds when every name in `names` names the file at `path`, its own among them.
fn own_names_only<S: PathStage>(
    stage: &mut S,
    path: &str,
    names: &[String],
) -> Result<(), Verdict> {
    check(names.iter().any(|name| name == path), || {
        format!("link_names of {path} answered {names:?}, without its own name")
    })?;
    for name in names {
        let same = stage.same_file(name, path)?;
        check(same, || format!("link_names of {path} answered {name}, another file"))?;
    }
    Ok(())
}

/// What `handler` answers for `extension` within `deadline`, unchecked from there when the stage
/// says its implementation does not serve it and the answer is `Unavailable`.
fn handler<S: PathStage>(
    stage: &S,
    extension: &str,
    deadline: Deadline,
) -> Result<Option<FileHandler>, Verdict> {
    let answer = stage.probe().handler(extension, deadline);
    answer.map_err(|error| match (stage.unserved("handler"), &error) {
        (Some(lacks), PlatformError::Unavailable { .. }) => lacks.into(),
        _ => failed("handler")(error),
    })
}

/// A final path that exists up to `existing`, with `missing` after it.
fn found(existing: &str, missing: &[&str]) -> FinalPath {
    FinalPath {
        existing: existing.to_owned(),
        missing: missing.iter().map(|part| (*part).to_owned()).collect(),
    }
}

/// Whether `answer` is a refusal of the path.
fn refused<T>(answer: &Result<T, PlatformError>) -> bool {
    matches!(answer, Err(PlatformError::Refused { .. }))
}

/// Whether `answer` says there is no file.
fn not_found<T>(answer: &Result<T, PlatformError>) -> bool {
    matches!(answer, Err(PlatformError::NotFound { .. }))
}
