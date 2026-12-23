//! The local time zone read from `etc/localtime` under a root of each test's own, as a link into
//! its `usr/share/zoneinfo` or a copy, and what is refused there; and the zones of the machine the
//! tests run on, each as its own `zdump` has it, and its local time as its `date` gives it.

use std::collections::BTreeMap;
use std::env::var_os;
use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::time::Duration;

use eileen_contracts::ids::{Date, WallTime};
use eileen_shell_linux::SysRoot;
use eileen_shell_linux::zone::{
    MAX_TZIF_BYTES, ZoneError, ZoneOffsets, local_offsets, local_offsets_under,
};
use eileen_stdx::clock::Clock as _;
use eileen_supervisor::{ChildSpec, spawn};
use rustix::fs::{CWD, Mode, mkfifoat};
use tokio::io::AsyncReadExt as _;
use tokio::time::timeout;

/// Where tzdata installs its time zone files.
const ZONEINFO: &str = "/usr/share/zoneinfo";

/// glibc's own reader of those files, in Ubuntu's `libc-bin`.
const ZDUMP: &str = "/usr/bin/zdump";

/// How long one run of a program may take. The sweep runs `zdump` three times, each about 0.2 s,
/// so all three end or fail within nextest's 30 s.
const WITHIN: Duration = Duration::from_secs(8);

/// A root of one test's own under Cargo's temporary folder, with an empty `etc`, removed with
/// everything in it when the guard drops, a failing test included.
struct Root(PathBuf);

impl Root {
    fn new(test: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("zone").join(test);
        let _ignored = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("etc")).unwrap();
        Self(dir)
    }

    fn sys(&self) -> SysRoot {
        SysRoot::at(&self.0)
    }

    fn localtime(&self) -> PathBuf {
        self.0.join("etc").join("localtime")
    }

    /// Copies the fixture `zone` into the root's `usr/share/zoneinfo` and links `etc/localtime`
    /// to it, relatively, as an installer would with the root at `/`.
    fn link(&self, zone: &str) {
        let target = self.0.join("usr/share/zoneinfo").join(zone);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::copy(fixture(zone), &target).unwrap();
        symlink(Path::new("../usr/share/zoneinfo").join(zone), self.localtime()).unwrap();
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        // Best effort: a leftover folder under the target folder is harmless.
        let _ignored = fs::remove_dir_all(&self.0);
    }
}

fn fixture(zone: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/zoneinfo").join(zone)
}

fn offsets(initial_min: i32, changes: &[(i64, i32)]) -> ZoneOffsets {
    let changes = changes.iter().map(|(at, offset)| (WallTime(at * 1_000_000), *offset)).collect();
    ZoneOffsets { initial_min, changes }
}

/// Every `TZif` file under [`ZONEINFO`], in order, links left out: none where the machine has no
/// tzdata.
fn installed_zones() -> Vec<PathBuf> {
    let mut folders = vec![PathBuf::from(ZONEINFO)];
    let mut zones = Vec::new();
    while let Some(folder) = folders.pop() {
        let Ok(entries) = fs::read_dir(&folder) else { continue };
        for path in entries.map(|entry| entry.unwrap().path()) {
            let meta = fs::symlink_metadata(&path).unwrap();
            if meta.is_dir() {
                folders.push(path);
            } else if meta.is_file() && fs::read(&path).unwrap().starts_with(b"TZif") {
                zones.push(path);
            }
        }
    }
    zones.sort();
    zones
}

/// What `program` prints, run with `args` from an empty environment, so with no `TZ`, and
/// expected to succeed within [`WITHIN`].
async fn output(program: &str, args: impl IntoIterator<Item = OsString>) -> String {
    let mut spec = ChildSpec::new("test.zone", program).args(args);
    spec.env_clear = true;
    spec.raw_stderr = true;
    let mut child = spawn(&spec).unwrap();
    let (mut stdout, mut stderr) = (child.take_stdout().unwrap(), child.take_stderr().unwrap());
    let (mut said, mut complaint) = (String::new(), String::new());
    let run = async {
        let read = tokio::try_join!(
            stdout.read_to_string(&mut said),
            stderr.read_to_string(&mut complaint)
        );
        read.unwrap();
        child.wait().await.unwrap()
    };
    let ended = timeout(WITHIN, run).await;
    let status = ended.unwrap_or_else(|_| panic!("{program} did not end in {WITHIN:?}"));
    assert!(status.success(), "{program}: {status}: {complaint}");
    said
}

/// Minutes east of UTC of an offset as `zdump -i` and `date +%z` write it, `+hh` or `+hhmm`;
/// `None` for anything else, an offset with seconds among it, which no zone has had since 1972.
fn minutes_east(text: &str) -> Option<i32> {
    let (sign, digits) = text.split_at_checked(1)?;
    let sign = match sign {
        "+" => 1,
        "-" => -1,
        _ => return None,
    };
    let hhmm = match (digits.len(), digits.parse::<u16>().ok()?) {
        (2, hours) => i32::from(hours) * 100,
        (4, hhmm) => i32::from(hhmm),
        _ => return None,
    };
    Some(sign * (hhmm / 100 * 60 + hhmm % 100))
}

/// A change as a line of `zdump -i` has it, `2026-03-08<tab>03<tab>-04<tab>EDT<tab>1`: the local
/// date and time it brings (`hh`, `hh:mm` or `hh:mm:ss`) and the offset from then on, then the
/// zone's abbreviation and whether it is daylight saving time, which are not read. Answers the
/// instant and the offset.
fn change(line: &str) -> Option<(WallTime, i32)> {
    let mut fields = line.split('\t');
    let (date, time, offset) = (fields.next()?, fields.next()?, minutes_east(fields.next()?)?);
    let (year, month_day) = date.split_once('-')?;
    let (month, day) = month_day.split_once('-')?;
    let date = Date::new(year.parse().ok()?, month.parse().ok()?, day.parse().ok()?).ok()?;
    let mut local = date.days_since_epoch() * 86_400;
    for (part, unit) in time.split(':').zip([3_600, 60, 1]) {
        local += part.parse::<i64>().ok()? * unit;
    }
    Some((WallTime((local - i64::from(offset) * 60) * 1_000_000), offset))
}

/// The zones `zdump -i` printed, by the path each was asked for as. A zone is a line
/// `TZ="<path>"`, one with the offset the window starts in (`-<tab>-<tab>+0530`) and one for each
/// change, with an empty line before the next zone. `zdump` has a line where the abbreviation or
/// daylight saving time alone changes too, which [`ZoneOffsets`] leaves out. Its manual calls the
/// format experimental, so a line that does not read fails the test as it is.
fn dumped(said: &str) -> BTreeMap<&str, ZoneOffsets> {
    let zone = |block| {
        let mut lines = str::lines(block);
        let first = lines.next().unwrap_or_default();
        let path = first.strip_prefix("TZ=\"").and_then(|rest| rest.strip_suffix('"'));
        let path = path.unwrap_or_else(|| panic!("zdump names no zone: {first:?}"));
        let first = lines.next().unwrap_or_default();
        let initial = first.strip_prefix("-\t-\t").and_then(|rest| rest.split('\t').next());
        let initial_min = initial.and_then(minutes_east);
        let initial_min =
            initial_min.unwrap_or_else(|| panic!("zdump's first offset for {path}: {first:?}"));
        let mut zone = ZoneOffsets { initial_min, changes: Vec::new() };
        for line in lines {
            let read = change(line);
            let (at, offset) = read.unwrap_or_else(|| panic!("zdump's line for {path}: {line:?}"));
            if offset != zone.changes.last().map_or(initial_min, |last| last.1) {
                zone.changes.push((at, offset));
            }
        }
        (path, zone)
    };
    said.trim_start().split("\n\n").map(zone).collect()
}

#[test]
fn the_zone_etc_localtime_links_to_is_read() {
    let root = Root::new("link");
    root.link("Pacific/Chatham");
    // glibc 2.39 for Pacific/Chatham: +13:45 in the southern summer, +12:45 from April.
    let chatham = offsets(
        825,
        &[(1_775_311_200, 765), (1_790_431_200, 825), (1_806_760_800, 765), (1_821_880_800, 825)],
    );
    assert_eq!(local_offsets_under(&root.sys(), 2026), Ok(chatham), "2026 and 2027");
}

#[test]
fn a_copy_at_etc_localtime_is_read_as_a_link_is() {
    let root = Root::new("copy");
    fs::copy(fixture("Asia/Kolkata"), root.localtime()).unwrap();
    assert_eq!(local_offsets_under(&root.sys(), 2026), Ok(offsets(330, &[])), "+5:30 always");
    fs::copy(fixture("slim/America/Santiago"), root.localtime()).unwrap();
    // glibc 2.39 for America/Santiago, whose slim file has its rule alone after 2023.
    let santiago = offsets(
        -180,
        &[
            (1_775_358_000, -240),
            (1_788_667_200, -180),
            (1_806_807_600, -240),
            (1_820_116_800, -180),
        ],
    );
    assert_eq!(local_offsets_under(&root.sys(), 2026), Ok(santiago), "a slim file");
}

#[test]
fn no_file_or_a_link_to_nothing_is_missing() {
    let root = Root::new("missing");
    assert_eq!(local_offsets_under(&root.sys(), 2026), Err(ZoneError::Missing), "no file");
    symlink("../usr/share/zoneinfo/Mars/Olympus_Mons", root.localtime()).unwrap();
    assert_eq!(local_offsets_under(&root.sys(), 2026), Err(ZoneError::Missing), "a dangling link");
}

#[test]
fn a_folder_or_a_fifo_is_refused_without_waiting() {
    let root = Root::new("not-a-file");
    let not_a_file = Err(ZoneError::Unreadable { detail: "not a regular file".to_owned() });
    fs::create_dir_all(root.localtime()).unwrap();
    assert_eq!(local_offsets_under(&root.sys(), 2026), not_a_file, "a folder");
    fs::remove_dir(root.localtime()).unwrap();
    // No process writes to the FIFO: an open that waited for a writer would never return.
    mkfifoat(CWD, root.localtime(), Mode::RUSR | Mode::WUSR).unwrap();
    assert_eq!(local_offsets_under(&root.sys(), 2026), not_a_file, "a FIFO");
}

#[test]
fn a_file_over_the_limit_or_not_a_time_zone_file_is_malformed() {
    let root = Root::new("malformed");
    let mut file = fs::read(fixture("America/New_York")).unwrap();
    // Bytes after the footer are not read, so a file at the limit reads and one past it is refused.
    file.resize(usize::try_from(MAX_TZIF_BYTES).unwrap(), b'x');
    fs::write(root.localtime(), &file).unwrap();
    let at_the_limit = local_offsets_under(&root.sys(), 2026).unwrap();
    assert_eq!(at_the_limit.initial_min, -300, "a file at the limit reads");
    file.push(b'x');
    fs::write(root.localtime(), &file).unwrap();
    let over = Err(ZoneError::Malformed { reason: "it is over 64 KiB" });
    assert_eq!(local_offsets_under(&root.sys(), 2026), over, "one byte over");
    fs::write(root.localtime(), "America/New_York\n").unwrap();
    let error = local_offsets_under(&root.sys(), 2026).unwrap_err();
    assert!(matches!(error, ZoneError::Malformed { .. }), "a zone's name: {error:?}");
}

#[test]
fn no_error_names_the_root() {
    let root = Root::new("no-path");
    let mut errors = vec![local_offsets_under(&root.sys(), 2026).unwrap_err()];
    fs::create_dir_all(root.localtime()).unwrap();
    errors.push(local_offsets_under(&root.sys(), 2026).unwrap_err());
    fs::remove_dir(root.localtime()).unwrap();
    fs::write(root.localtime(), "TZif").unwrap();
    errors.push(local_offsets_under(&root.sys(), 2026).unwrap_err());
    let root_text = root.0.to_str().unwrap();
    for error in errors {
        let text = error.to_string();
        assert!(text.starts_with("/etc/localtime "), "names the fixed file: {text}");
        assert!(!text.contains(root_text) && !text.contains("zone/no-path"), "no root: {text}");
    }
}

#[test]
fn the_zones_of_this_machine_read() {
    // The machine's own zone: read, or missing where a container has none, never refused.
    match local_offsets(2026) {
        Ok(_) | Err(ZoneError::Missing) => {}
        Err(error) => panic!("this machine's /etc/localtime: {error}"),
    }
    // Every time zone file the machine has, where it has tzdata.
    let root = Root::new("installed");
    let zones = installed_zones();
    for path in &zones {
        fs::copy(path, root.localtime()).unwrap();
        for year in [1970, 2026, 2037, 2040] {
            let read_back = local_offsets_under(&root.sys(), year);
            assert!(read_back.is_ok(), "{}: {read_back:?}", path.display());
        }
    }
    let read = zones.len();
    assert!(read == 0 || read > 300, "a tzdata install has hundreds of zones: {read}");
}

/// Each installed zone over three windows of two years: from 2026, which a fat file's table holds;
/// from 2037, that table's last year and the first its footer's rule alone gives; and from 2040,
/// all the rule's. The tables of `Asia/Gaza` and `Asia/Hebron` run to 2086 (tzdata 2026c), so no
/// window reaches their rule.
#[tokio::test]
async fn every_installed_zone_reads_as_zdump_has_it() {
    // Not `right/`, whose files count leap seconds: the times in them are not Unix times.
    let right = Path::new(ZONEINFO).join("right");
    let zones: Vec<_> = installed_zones().into_iter().filter(|p| !p.starts_with(&right)).collect();
    if zones.is_empty() || !Path::new(ZDUMP).is_file() {
        let lacks = if zones.is_empty() { ZONEINFO } else { ZDUMP };
        assert!(var_os("CI").is_none(), "no zone was compared: nothing to read at {lacks}");
        println!("skipped: nothing to read at {lacks}");
        return;
    }
    let root = Root::new("zdump");
    let mut differ = Vec::new();
    for year in [2026, 2037, 2040] {
        // From one January 1, 00:00 UTC, to the one two years later. glibc 2.39's `zdump` has a
        // change at the first of those seconds in its first offset, and one at the last as a
        // change, where the reader has it the other way round; no zone changes at either.
        let window = format!("{year},{}", year + 2);
        let options = ["-i", "-c", &window].map(OsString::from);
        let said = output(ZDUMP, options.into_iter().chain(zones.iter().map(Into::into))).await;
        let dumped = dumped(&said);
        for path in &zones {
            let has = dumped.get(path.to_str().unwrap());
            let has = has.unwrap_or_else(|| panic!("zdump left out {}", path.display()));
            fs::copy(path, root.localtime()).unwrap();
            let read = local_offsets_under(&root.sys(), year);
            if read.as_ref() != Ok(has) {
                let zone = path.display();
                differ.push(format!("{zone} from {year}: read {read:?}, zdump has {has:?}"));
            }
        }
    }
    println!("{} zones compared with zdump", zones.len());
    assert!(differ.is_empty(), "{} readings differ:\n{}", differ.len(), differ.join("\n"));
}

#[tokio::test]
async fn this_machine_agrees_with_date_now() {
    let now = || eileen_stdx::clock::system().wall();
    let before = now();
    let zone = match local_offsets(before.date().y) {
        Ok(zone) => zone,
        // The caller keeps UTC without the file, and so does GNU's `date`, by glibc. Ubuntu 26.04's
        // `date` is the Rust coreutils', whose answer there is not checked yet.
        Err(ZoneError::Missing) => offsets(0, &[]),
        Err(error) => panic!("this machine's /etc/localtime: {error}"),
    };
    let said = output("/usr/bin/date", ["+%z".into()]).await;
    let date_min = minutes_east(said.trim()).unwrap_or_else(|| panic!("date said {said:?}"));
    // As `eileen-core`'s `LocalTime::offset_at` reads them, once before `date` ran and once after,
    // since the zone can change in between.
    let read = [before, now()].map(|at| {
        let in_force = zone.changes.iter().take_while(|(from, _)| *from <= at).last();
        in_force.map_or(zone.initial_min, |(_, offset)| *offset)
    });
    assert!(read.contains(&date_min), "read {read:?} minutes, before and after date said {said}");
}
