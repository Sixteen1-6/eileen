//! `WinPathProbe`: the Windows reads behind the runtime's path classification (BUILD.md
//! sections 2.12 and 3.4, decision D86).
//!
//! The link walk is the part that keeps a probe from opening what it must not. Each component
//! of a path is opened as itself, never through a link: a symbolic link or junction is read
//! instead of followed, its target checked against the allow-list, and the walk goes on along
//! the target. So every open reaches only folders this walk has already seen are not links,
//! and a link to a UNC path or a pipe is refused before anything opens it.

use std::collections::VecDeque;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::{Arc, OnceLock};

use eileen_contracts::ids::MonoTime;
use eileen_platform::{
    Deadline, FileHandler, FinalPath, PathProbe, PlatformError, ShareKind, path_allow_listed,
    path_fully_qualified,
};
use eileen_stdx::clock::Clock;

use crate::ffi::{self, Last};

/// How many links one walk follows, as many as Windows itself follows in one open.
const MAX_HOPS: usize = 63;

/// How many components one walk opens, links' targets included.
const MAX_OPENS: usize = 1_024;

/// How many names of one file [`PathProbe::link_names`] reads.
const MAX_NAMES: usize = 64;

/// The reparse tag of a symbolic link.
const TAG_SYMLINK: u32 = 0xA000_000C;
/// The reparse tag of a junction (a mount point).
const TAG_JUNCTION: u32 = 0xA000_0003;
/// The bit of a reparse tag that says it names another file, as a link does.
const TAG_NAME_SURROGATE: u32 = 0x2000_0000;
/// A symbolic link whose target is relative to the folder that holds it.
const SYMLINK_RELATIVE: u32 = 1;

/// The administrative share bit of a share's type.
const STYPE_SPECIAL: u32 = 0x8000_0000;
/// The bits of a share's type that say what it shares.
const STYPE_MASK: u32 = 0xFF;
/// A shared folder, as opposed to a printer or a device.
const STYPE_DISKTREE: u32 = 0;

/// The Windows [`PathProbe`].
///
/// It reads the time from its clock to keep each call's deadline, and this computer's names
/// once, on the first share it is asked about.
pub struct WinPathProbe {
    clock: Arc<dyn Clock>,
    names: OnceLock<Vec<String>>,
}

impl WinPathProbe {
    /// A probe that keeps deadlines by `clock`.
    #[must_use]
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self { clock, names: OnceLock::new() }
    }

    fn budget(&self, deadline: Deadline, call: &'static str) -> Budget<'_> {
        let budget = u64::try_from(deadline.budget().as_nanos()).unwrap_or(u64::MAX);
        let until = self.clock.mono().0.saturating_add(budget);
        Budget { clock: self.clock.as_ref(), until: MonoTime(until), call }
    }

    /// Whether `host` names this computer: `localhost`, a literal loopback address in any
    /// form Windows reads one, or one of its own names, compared as text.
    fn this_machine(&self, host: &str) -> bool {
        let host = host.strip_suffix('.').unwrap_or(host);
        if host.eq_ignore_ascii_case("localhost") {
            return true;
        }
        if let Some(address) = address(host) {
            return address.is_loopback();
        }
        self.names
            .get_or_init(ffi::computer_names)
            .iter()
            .any(|name| name.eq_ignore_ascii_case(host))
    }
}

impl Default for WinPathProbe {
    fn default() -> Self {
        Self::new(Arc::new(*eileen_stdx::clock::system()))
    }
}

impl fmt::Debug for WinPathProbe {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WinPathProbe").finish_non_exhaustive()
    }
}

impl PathProbe for WinPathProbe {
    fn full_path(&self, path: &str) -> Result<String, PlatformError> {
        path_fully_qualified(path)?;
        ffi::full_path(path)
    }

    fn final_path(&self, path: &str, deadline: Deadline) -> Result<FinalPath, PlatformError> {
        let full = allowed(path)?;
        let budget = self.budget(deadline, "final_path");
        let (root, parts) = split(&full)?;
        let walked = Walk::new(&budget).resolve(verbatim(&root), parts)?;
        budget.check()?;
        let file = ffi::open(&walked.existing, Last::Followed)?
            .ok_or(PlatformError::NotFound { what: "path" })?;
        Ok(FinalPath { existing: ffi::final_name(&file)?, missing: walked.missing })
    }

    fn link_names(&self, path: &str, deadline: Deadline) -> Result<Vec<String>, PlatformError> {
        let budget = self.budget(deadline, "link_names");
        let (root, exact) = exact(path, &budget)?;
        let file =
            ffi::open(&exact, Last::Link)?.ok_or(PlatformError::NotFound { what: "path" })?;
        if ffi::reparse_tag(&file)?.is_some_and(names_another) {
            return Err(PlatformError::Refused { what: "path", reason: "a link" });
        }
        if ffi::link_count(&file)? <= 1 {
            return Ok(vec![path.to_owned()]);
        }
        budget.check()?;
        let volume = root.trim_end_matches('\\');
        let names = ffi::file_names(&exact, MAX_NAMES)?;
        Ok(names.into_iter().map(|name| format!("{volume}{name}")).collect())
    }

    fn short_path(&self, path: &str, deadline: Deadline) -> Result<Option<String>, PlatformError> {
        let budget = self.budget(deadline, "short_path");
        let (_, exact) = exact(path, &budget)?;
        budget.check()?;
        let short = ffi::short_path(&exact)?;
        Ok((short != exact).then_some(short))
    }

    fn share(
        &self,
        host: &str,
        share: &str,
        deadline: Deadline,
    ) -> Result<ShareKind, PlatformError> {
        self.budget(deadline, "share").check()?;
        if !self.this_machine(host) {
            return Ok(ShareKind::NotThisMachine);
        }
        let Some(kind) = ffi::share_type(share)? else { return Ok(ShareKind::OtherShare) };
        let special = kind & STYPE_SPECIAL != 0 && kind & STYPE_MASK == STYPE_DISKTREE;
        Ok(match (special, drive_share(share)) {
            (true, Some(letter)) => ShareKind::AdminDrive(letter),
            _ => ShareKind::OtherShare,
        })
    }

    fn shortcut_target(
        &self,
        _path: &str,
        _deadline: Deadline,
    ) -> Result<Option<String>, PlatformError> {
        Err(PlatformError::Unavailable { what: "shortcut targets, until the shell's COM thread" })
    }

    fn handler(
        &self,
        _extension: &str,
        _deadline: Deadline,
    ) -> Result<Option<FileHandler>, PlatformError> {
        Err(PlatformError::Unavailable { what: "file handlers, until the shell's COM thread" })
    }
}

/// One call's deadline on the probe's clock.
struct Budget<'a> {
    clock: &'a dyn Clock,
    until: MonoTime,
    call: &'static str,
}

impl Budget<'_> {
    fn check(&self) -> Result<(), PlatformError> {
        if self.clock.mono() >= self.until {
            Err(PlatformError::DeadlineExceeded { call: self.call })
        } else {
            Ok(())
        }
    }
}

/// What a walk found: the deepest part that exists, reached through no link, and the parts
/// after it.
struct Walked {
    existing: String,
    missing: Vec<String>,
    /// How many links, junctions and substituted drives the walk went through.
    hops: usize,
}

/// One walk along a path and the targets of the links on it.
struct Walk<'a> {
    budget: &'a Budget<'a>,
    hops: usize,
    opens: usize,
}

impl<'a> Walk<'a> {
    const fn new(budget: &'a Budget<'a>) -> Self {
        Self { budget, hops: 0, opens: 0 }
    }

    /// Walks `parts` from `root`, a root spelled under `\\?\`.
    fn resolve(mut self, root: String, parts: Vec<String>) -> Result<Walked, PlatformError> {
        let (mut root, ahead) = self.enter(root)?;
        let mut done: Vec<String> = Vec::new();
        let mut queue: VecDeque<String> = ahead.into_iter().chain(parts).collect();
        while let Some(part) = queue.pop_front() {
            self.spend()?;
            let parent = joined(&root, &done);
            let next = if done.is_empty() {
                format!("{parent}{part}")
            } else {
                format!("{parent}\\{part}")
            };
            let Some(file) = ffi::open(&next, Last::Link)? else {
                let missing = std::iter::once(part).chain(queue).collect();
                return Ok(Walked { existing: parent, missing, hops: self.hops });
            };
            match ffi::reparse_tag(&file)? {
                Some(tag @ (TAG_SYMLINK | TAG_JUNCTION)) => {
                    self.hop()?;
                    let target = link_target(tag, &ffi::reparse_data(&file)?)?;
                    let ahead = match target {
                        Target::Absolute(target) => {
                            path_allow_listed(&target)?;
                            let (target_root, target_parts) = split(&target)?;
                            let (entered, mut ahead) = self.enter(target_root)?;
                            root = entered;
                            done.clear();
                            ahead.extend(target_parts);
                            ahead
                        }
                        Target::Relative(target) => relative(&target, &mut done)?,
                    };
                    for part in ahead.into_iter().rev() {
                        queue.push_front(part);
                    }
                }
                Some(tag) if names_another(tag) => {
                    return Err(PlatformError::Refused {
                        what: "path",
                        reason: "an unknown kind of link",
                    });
                }
                _ => done.push(part),
            }
        }
        Ok(Walked { existing: joined(&root, &done), missing: Vec::new(), hops: self.hops })
    }

    /// Enters a drive or volume root spelled under `\\?\` only once the object manager says
    /// it names a local volume. A drive letter is a name in the user's own device map, which
    /// any process of the user can point anywhere without privilege (a mapped network drive,
    /// or `DefineDosDeviceW` to the pipe file system), so its spelling alone proves nothing.
    /// A substituted drive is followed to its folder like a junction. Answers the root of the
    /// volume reached and the folders to walk below it first.
    fn enter(&mut self, root: String) -> Result<(String, Vec<String>), PlatformError> {
        let mut root = root;
        let mut ahead: Vec<String> = Vec::new();
        loop {
            self.spend()?;
            let name = root
                .strip_prefix(r"\\?\")
                .and_then(|name| name.strip_suffix('\\'))
                .ok_or(NOT_PLAIN)?;
            match device(&ffi::dos_device(name)?) {
                Device::Volume => break,
                Device::Substituted(folder) => {
                    self.hop()?;
                    path_allow_listed(&folder)?;
                    let (folder_root, folder_parts) = split(&folder)?;
                    root = folder_root;
                    ahead.splice(..0, folder_parts);
                }
                Device::Other => return Err(NOT_LOCAL),
            }
        }
        ffi::open(&root, Last::Followed)?.ok_or(PlatformError::NotFound { what: "drive" })?;
        Ok((root, ahead))
    }

    const fn hop(&mut self) -> Result<(), PlatformError> {
        self.hops = self.hops.saturating_add(1);
        if self.hops > MAX_HOPS {
            return Err(PlatformError::Refused { what: "path", reason: "too many links" });
        }
        Ok(())
    }

    fn spend(&mut self) -> Result<(), PlatformError> {
        self.budget.check()?;
        self.opens = self.opens.saturating_add(1);
        if self.opens > MAX_OPENS {
            return Err(PlatformError::Refused { what: "path", reason: "too many components" });
        }
        Ok(())
    }
}

/// What a drive or volume name stands for in the object manager.
#[derive(Debug, PartialEq, Eq)]
enum Device {
    /// A local disk volume.
    Volume,
    /// A substituted drive: a folder, spelled under `\\?\`.
    Substituted(String),
    /// Anything else: a network redirector, a pipe or another device.
    Other,
}

/// What a `QueryDosDeviceW` answer names.
fn device(target: &str) -> Device {
    if let Some(folder) = target.strip_prefix(r"\??\") {
        return Device::Substituted(format!(r"\\?\{folder}"));
    }
    match target.strip_prefix(r"\Device\HarddiskVolume") {
        Some(rest) if !rest.contains('\\') => Device::Volume,
        _ => Device::Other,
    }
}

/// What a root that names no local volume answers.
const NOT_LOCAL: PlatformError =
    PlatformError::Refused { what: "path", reason: "the drive is not a local volume" };

/// The volume root of an existing path reached through no link or substituted drive, as the
/// caller spelled it, and the path spelled under `\\?\`. `link_names` and `short_path` open
/// it, and their Win32 calls follow links, so they take only a path `final_path` would answer
/// unchanged.
fn exact(path: &str, budget: &Budget<'_>) -> Result<(String, String), PlatformError> {
    let full = allowed(path)?;
    let (root, parts) = split(&full)?;
    let walked = Walk::new(budget).resolve(verbatim(&root), parts.clone())?;
    if walked.hops > 0 || !walked.missing.is_empty() {
        return Err(PlatformError::Refused { what: "path", reason: "not a final path" });
    }
    Ok((root.clone(), joined(&verbatim(&root), &parts)))
}

/// `path` as Windows reads it, on section 2.12's allow-list both as written and as read.
///
/// A DOS device name has a drive path's form (`C:\x\NUL`) until `GetFullPathNameW` turns it
/// into `\\.\NUL`, so the rule is applied to the full path again here, whatever the caller
/// did. A `\\?\` or `\??\` path is taken as written, as Windows takes it.
fn allowed(path: &str) -> Result<String, PlatformError> {
    path_allow_listed(path)?;
    if path.starts_with(r"\\?\") || path.starts_with(r"\??\") {
        return Ok(path.to_owned());
    }
    let full = ffi::full_path(path)?;
    path_allow_listed(&full)?;
    Ok(full)
}

/// A root spelled under `\\?\`, so no open applies Win32's rules to a component after it: a
/// link's relative target could otherwise name `NUL` or end in a dot.
fn verbatim(root: &str) -> String {
    if root.starts_with(r"\\?\") {
        return root.to_owned();
    }
    format!(r"\\?\{}", root.strip_prefix(r"\\.\").unwrap_or(root))
}

/// Whether a reparse tag names another file, as a link does.
const fn names_another(tag: u32) -> bool {
    tag & TAG_NAME_SURROGATE != 0
}

/// `root` and the components after it, as one path.
fn joined(root: &str, parts: &[String]) -> String {
    let mut path = root.to_owned();
    path.push_str(&parts.join("\\"));
    path
}

/// What a link whose reparse data cannot be read answers.
const UNREADABLE: PlatformError =
    PlatformError::Refused { what: "link", reason: "unreadable reparse data" };

/// What [`split`] answers for a path it cannot split.
const NOT_PLAIN: PlatformError =
    PlatformError::Refused { what: "path", reason: "not a plain drive or volume path" };

/// A link's target as its reparse data stores it.
#[derive(Debug, PartialEq, Eq)]
enum Target {
    /// A full path, with `\??\` spelled `\\?\`.
    Absolute(String),
    /// A symbolic link's target relative to the folder that holds it.
    Relative(String),
}

/// The substitute name of a symbolic link's or junction's `REPARSE_DATA_BUFFER`.
fn link_target(tag: u32, data: &[u8]) -> Result<Target, PlatformError> {
    let field = |at: usize| -> Option<usize> {
        let bytes = data.get(at..at.checked_add(2)?)?;
        Some(usize::from(u16::from_le_bytes([*bytes.first()?, *bytes.get(1)?])))
    };
    let (offset, length) = (field(8).ok_or(UNREADABLE)?, field(10).ok_or(UNREADABLE)?);
    let (names_at, relative) = if tag == TAG_SYMLINK {
        let flags = data.get(16..20).ok_or(UNREADABLE)?;
        let flags = u32::from_le_bytes(flags.try_into().map_err(|_| UNREADABLE)?);
        (20, flags & SYMLINK_RELATIVE != 0)
    } else {
        (16, false)
    };
    let start = offset.checked_add(names_at).ok_or(UNREADABLE)?;
    let end = start.checked_add(length).ok_or(UNREADABLE)?;
    let bytes = data.get(start..end).ok_or(UNREADABLE)?;
    let units: Vec<u16> =
        bytes.as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
    let name = String::from_utf16(&units).map_err(|_| UNREADABLE)?;
    if relative {
        return Ok(Target::Relative(name));
    }
    // Windows follows an absolute target only in the object manager's spelling; a Win32
    // spelling such as `C:\x\COM1` would get Win32's device rules here and nowhere else.
    let rest = name.strip_prefix(r"\??\").ok_or(PlatformError::Refused {
        what: "link",
        reason: "an absolute target not under the object namespace",
    })?;
    Ok(Target::Absolute(format!(r"\\?\{rest}")))
}

/// Applies a relative link target to the folder that holds the link, as Windows does: `..`
/// leaves a folder, a leading backslash starts from the drive's root. Answers the components
/// still to walk.
fn relative(target: &str, done: &mut Vec<String>) -> Result<Vec<String>, PlatformError> {
    if target.contains('/') {
        return Err(PlatformError::Refused {
            what: "link",
            reason: "a slash in a relative target",
        });
    }
    if target.starts_with('\\') {
        done.clear();
    }
    let mut ahead: Vec<String> = Vec::new();
    for part in target.split('\\') {
        match part {
            "" | "." => {}
            ".." => {
                if ahead.pop().is_none() {
                    done.pop();
                }
            }
            part => ahead.push(part.to_owned()),
        }
    }
    Ok(ahead)
}

/// Splits an allow-listed path into its root, which ends in a backslash, and its components.
/// `\??\` is spelled `\\?\`, which means the same. Under `\\?\` only a backslash separates,
/// because Windows takes the path as written. An empty, `.` or `..` component is refused: a
/// full path holds none, and Windows would not apply one under `\\?\`.
fn split(path: &str) -> Result<(String, Vec<String>), PlatformError> {
    let (prefix, rest, verbatim) =
        if let Some(rest) = path.strip_prefix(r"\\?\").or_else(|| path.strip_prefix(r"\??\")) {
            (r"\\?\", rest, true)
        } else if let Some(rest) = path.strip_prefix(r"\\.\") {
            (r"\\.\", rest, false)
        } else {
            ("", path, false)
        };
    let root_end = if rest.get(1..2) == Some(":") {
        3
    } else {
        rest.find('\\').map(|at| at + 1).ok_or(NOT_PLAIN)?
    };
    let (root, tail) =
        (rest.get(..root_end).ok_or(NOT_PLAIN)?, rest.get(root_end..).ok_or(NOT_PLAIN)?);
    let tail = tail.strip_suffix(['\\', '/']).unwrap_or(tail);
    let separators: &[char] = if verbatim { &['\\'] } else { &['\\', '/'] };
    let mut parts = Vec::new();
    if !tail.is_empty() {
        for part in tail.split(separators) {
            if matches!(part, "" | "." | "..") {
                return Err(NOT_PLAIN);
            }
            parts.push(part.to_owned());
        }
    }
    Ok((format!("{prefix}{}\\", root.trim_end_matches(['\\', '/'])), parts))
}

/// The drive letter of an administrative drive share's name, such as `C$`.
fn drive_share(share: &str) -> Option<char> {
    let mut chars = share.chars();
    match (chars.next(), chars.next(), chars.next()) {
        (Some(letter), Some('$'), None) if letter.is_ascii_alphabetic() => {
            Some(letter.to_ascii_uppercase())
        }
        _ => None,
    }
}

/// A host written as an address: dotted IPv4 in the loose forms Windows reads (`127.1`,
/// `0x7f.0.0.1`, `2130706433`), IPv6 in brackets or as an `ipv6-literal.net` name.
fn address(host: &str) -> Option<IpAddr> {
    let bare = host.strip_prefix('[').and_then(|host| host.strip_suffix(']')).unwrap_or(host);
    if let Ok(address) = bare.parse::<Ipv6Addr>() {
        return Some(IpAddr::V6(address));
    }
    let suffix = ".ipv6-literal.net";
    let literal = host.len().checked_sub(suffix.len()).and_then(|at| {
        host.get(at..).filter(|end| end.eq_ignore_ascii_case(suffix)).and_then(|_| host.get(..at))
    });
    if let Some(literal) = literal {
        let spelled: String = literal.chars().map(|ch| if ch == '-' { ':' } else { ch }).collect();
        let unzoned = spelled.split(['s', 'S']).next().unwrap_or_default();
        return unzoned.parse::<Ipv6Addr>().ok().map(IpAddr::V6);
    }
    loose_ipv4(host).map(IpAddr::V4)
}

/// An IPv4 address in the forms `inet_aton` reads: one to four parts, each decimal, octal
/// with a leading zero or hexadecimal with `0x`, the last part filling the bytes left.
fn loose_ipv4(host: &str) -> Option<Ipv4Addr> {
    let parts: Vec<u32> = host.split('.').map(number).collect::<Option<_>>()?;
    let (last, head) = parts.split_last()?;
    if head.len() > 3 || head.iter().any(|part| *part > 0xFF) {
        return None;
    }
    let fills = 4_usize.checked_sub(head.len())?;
    if fills < 4 && u64::from(*last) >> (8 * fills) != 0 {
        return None;
    }
    let mut bytes = [0_u8; 4];
    for (byte, part) in bytes.iter_mut().zip(head) {
        *byte = u8::try_from(*part).ok()?;
    }
    let tail = last.to_be_bytes();
    for (byte, part) in bytes.iter_mut().rev().zip(tail.iter().rev()).take(fills) {
        *byte = *part;
    }
    Some(Ipv4Addr::from(bytes))
}

/// One part of a loose IPv4 address.
fn number(part: &str) -> Option<u32> {
    let (digits, radix) =
        if let Some(hex) = part.strip_prefix("0x").or_else(|| part.strip_prefix("0X")) {
            (hex, 16)
        } else if let Some(octal) = part.strip_prefix('0').filter(|octal| !octal.is_empty()) {
            (octal, 8)
        } else {
            (part, 10)
        };
    if digits.is_empty() || !digits.chars().all(|ch| ch.is_digit(radix)) {
        return None;
    }
    u32::from_str_radix(digits, radix).ok()
}

#[cfg(test)]
mod tests;
