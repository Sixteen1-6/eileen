//! What ran while everything was allowed, and when that began and ended: a file for each day in
//! Mesh's folder, beside the paired computers, for 30 days (BUILD.md section 2.20).
//!
//! - **A row is on the disk before its yes goes out.** [`Record::write`] waits for that, and where
//!   it fails nothing is allowed any more.
//! - **Nothing is written over.** Each row says its own format (decision D102), so an older Eileen
//!   and a newer one can add to the same file. One that a full disk or a crash cut off stays as it
//!   is, and the next one begins a line of its own.
//! - **It can be read in a terminal.** What an agent wrote stands in one line of JSON, and each
//!   character that hides, moves or breaks what is around it is written as its number.
//!
//! # Prior art
//!
//! Read on 2026-12-25. sudo (3d19f16a6b, `lib/eventlog/eventlog.c`) hands each line to the system
//! and waits for no disk, and by default runs a command that it could not log. Teleport (1283425b60,
//! `lib/srv/sess.go`) lets its administrator choose: a session ends when its recording fails, or it
//! goes on without one. Here there is no choice, since what nobody is asked must be on record.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use eileen_contracts::ids::{BypassId, Date, WallTime};
use eileen_contracts::mesh::WantNeed;
use eileen_mesh::serve::Request;
use eileen_trace::file::rfc3339;
use serde_json::{Value, json};

use super::allow::Target;
use super::visible::is_seen;

/// The format of a row.
const FORMAT: u32 = 1;
/// How many days a file stays after its own.
const DAYS: i64 = 30;
/// What the name of each file begins and ends with. The day stands between.
const BEGINS: &str = "allowed.";
const ENDS: &str = ".jsonl";

/// Why it is over that everything was allowed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum End {
    /// The person turned it off here.
    TurnedOff,
    /// Its time was over.
    Time,
    /// The person allowed the same again, for another time.
    Replaced,
    /// It ended at that computer: somebody did that, its terminal stood still, or Eileen was started
    /// again there.
    There,
    /// Nothing there shows it to whoever sits at that computer.
    NotShown,
    /// That computer's Eileen does not know it.
    TooOld,
    /// The agent ended.
    AgentEnded,
    /// That computer is not paired with this one any more.
    Unpaired,
    /// A row could not be written.
    NoRecord,
    /// Nobody can read or type here any more.
    Nobody,
    /// `eileen mesh serve` ended here.
    Stopped,
}

impl End {
    /// Whether the other computer hears of it from here, and so may still take a yes that was on
    /// its way. It counts the time of the mode itself.
    pub(super) const fn is_known_here_first(self) -> bool {
        matches!(self, Self::TurnedOff | Self::NoRecord | Self::Nobody | Self::Stopped)
    }

    const fn word(self) -> &'static str {
        match self {
            Self::TurnedOff => "turned_off",
            Self::Time => "time",
            Self::Replaced => "replaced",
            Self::There => "there",
            Self::NotShown => "not_shown",
            Self::TooOld => "too_old",
            Self::AgentEnded => "agent_ended",
            Self::Unpaired => "unpaired",
            Self::NoRecord => "no_record",
            Self::Nobody => "nobody",
            Self::Stopped => "stopped",
        }
    }
}

/// Something to put on record.
#[derive(Debug, Clone, Copy)]
pub(super) enum Row<'a> {
    /// Everything is allowed for `target`, for this time or until it is turned off.
    Began { bypass: BypassId, target: &'a Target, time: Option<Duration> },
    /// This was let through, after the person's finger where it needs that too.
    Allowed { bypass: BypassId, request: &'a Request },
    /// It is over, after so many of those.
    Ended { bypass: BypassId, target: &'a Target, why: End, calls: u32 },
}

impl Row<'_> {
    /// What it says, in the order in which a person reads it.
    fn fields(&self) -> Vec<(&'static str, Value)> {
        match self {
            Self::Began { bypass, target, time } => vec![
                ("what", json!("began")),
                ("bypass", json!(bypass)),
                ("machine", json!(target.machine.as_str())),
                ("agent", json!(target.agent)),
                ("whom", json!(target.name)),
                ("seconds", json!(time.map(|time| time.as_secs()))),
            ],
            Self::Allowed { bypass, request } => vec![
                ("what", json!("allowed")),
                ("computer", json!(request.computer)),
                ("label", json!(request.label)),
                ("route", json!(request.route)),
                // Without this it would have been refused, or asked.
                ("tier", json!(if request.want.needs.contains(&WantNeed::Bypass) { 3 } else { 2 })),
                ("bypass", json!(bypass)),
                ("machine", json!(request.machine.as_str())),
                ("agent", json!(request.agent)),
                ("request", json!(request.number)),
                ("asked", json!(rfc3339(request.asked))),
            ],
            Self::Ended { bypass, target, why, calls } => vec![
                ("what", json!("ended")),
                ("bypass", json!(bypass)),
                ("machine", json!(target.machine.as_str())),
                ("agent", json!(target.agent)),
                ("whom", json!(target.name)),
                ("why", json!(why.word())),
                ("calls", json!(calls)),
            ],
        }
    }

    /// Its line, which is JSON.
    fn line(&self, at: WallTime) -> serde_json::Result<String> {
        let mut fields = vec![("format", json!(FORMAT)), ("at", json!(rfc3339(at)))];
        fields.extend(self.fields());
        let mut parts: Vec<_> =
            fields.into_iter().map(|(name, value)| format!("\"{name}\":{value}")).collect();
        if let Self::Allowed { request, .. } = self {
            // The whole of it, in the words in which it came.
            parts.push(format!("\"want\":{}", serde_json::to_string(&request.want)?));
        }
        let parts: Vec<_> = parts.join(",").chars().map(told).collect();
        Ok(format!("{{{}}}\n", parts.concat()))
    }
}

/// `c`, or its number in JSON where nobody would see it. Only within a text can that be, and there
/// the number says the same.
fn told(c: char) -> String {
    if is_seen(c) {
        return c.into();
    }
    let units = c.encode_utf16(&mut [0; 2]).to_vec();
    units.iter().map(|unit| format!("\\u{unit:04x}")).collect::<Vec<_>>().concat()
}

/// The files. None stays open, or the rows would go on into one that somebody removed.
#[derive(Debug)]
pub(in crate::mesh) struct Record {
    folder: PathBuf,
}

impl Record {
    /// The record in `folder`, which is there and which only this user can read.
    pub(in crate::mesh) fn new(folder: &Path) -> Self {
        Self { folder: folder.to_owned() }
    }

    /// The file that a row of that time goes into.
    pub(super) fn file(&self, at: WallTime) -> PathBuf {
        self.folder.join(format!("{BEGINS}{}{ENDS}", at.date()))
    }

    /// Opens the file of that time, as each row does. So whoever wants to put something on record
    /// can hear beforehand that this does not work.
    pub(super) fn opens(&self, at: WallTime) -> io::Result<()> {
        ends_a_line(&self.file(at)).map(drop)
    }

    /// Writes a row, and waits until it is on the disk.
    pub(super) fn write(&self, row: &Row<'_>, at: WallTime) -> io::Result<()> {
        let line = row.line(at)?;
        let mut file = ends_a_line(&self.file(at))?;
        let is_first = file.metadata()?.len() == 0;
        file.write_all(line.as_bytes())?;
        file.sync_data()?;
        // The folder has the name of a new file. Windows opens no folder for this.
        if is_first && !cfg!(windows) {
            File::open(&self.folder)?.sync_all()?;
        }
        Ok(())
    }

    /// Removes the files that are too old. One that cannot be removed goes at the next time.
    pub(in crate::mesh) fn forgets(&self, now: WallTime) {
        let oldest = now.date().days_since_epoch().saturating_sub(DAYS);
        let Ok(entries) = fs::read_dir(&self.folder) else { return };
        for entry in entries.filter_map(Result::ok) {
            let name = entry.file_name();
            let day = name.to_str().and_then(|name| name.strip_prefix(BEGINS)?.strip_suffix(ENDS));
            let day = day.and_then(|day| day.parse::<Date>().ok());
            if day.is_some_and(|day| day.days_since_epoch() < oldest) {
                drop(fs::remove_file(entry.path()));
            }
        }
    }
}

/// Opens a file to add to it, for this user alone. Whatever is in it ends its last line.
fn ends_a_line(path: &Path) -> io::Result<File> {
    let mut opens = OpenOptions::new();
    opens.read(true).append(true).create(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opens, 0o600);
    let mut file = opens.open(path)?;
    if file.metadata()?.len() > 0 {
        let mut last = [0];
        file.seek(SeekFrom::End(-1))?;
        file.read_exact(&mut last)?;
        if last != *b"\n" {
            file.write_all(b"\n")?;
        }
    }
    Ok(file)
}

#[cfg(test)]
pub(in crate::mesh) mod tests {
    use std::env::temp_dir;
    use std::process::id;
    use std::sync::atomic::{AtomicU32, Ordering};

    use eileen_contracts::ids::{AgentId, Untrusted};
    use eileen_contracts::mesh::WantReason;
    use eileen_mesh::node::MachineId;

    use super::super::tests::{bash, wanted};
    use super::*;

    /// A day in microseconds.
    const DAY: i64 = 24 * 60 * 60 * 1_000_000;
    /// 2026-12-25, a little after midnight.
    pub(in crate::mesh) const NOW: WallTime = WallTime(1_798_156_800_000_000 + 61_000_000);

    /// A folder of one test, which is gone after it.
    pub(in crate::mesh) struct Folder(pub(in crate::mesh) PathBuf);

    impl Folder {
        pub(in crate::mesh) fn new() -> Self {
            static LAST: AtomicU32 = AtomicU32::new(0);
            let number = LAST.fetch_add(1, Ordering::Relaxed);
            let folder = temp_dir().join(format!("eileen-mesh-record-{}-{number}", id()));
            drop(fs::remove_dir_all(&folder));
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        pub(in crate::mesh) fn names(&self) -> Vec<String> {
            let entries = fs::read_dir(&self.0).unwrap();
            let mut names: Vec<_> =
                entries.map(|one| one.unwrap().file_name().into_string().unwrap()).collect();
            names.sort_unstable();
            names
        }

        fn read(&self, name: &str) -> String {
            fs::read_to_string(self.0.join(name)).unwrap()
        }

        /// What each row of the only day says: `began`, `allowed 3` or `ended time`.
        pub(in crate::mesh) fn rows(&self) -> Vec<String> {
            let names = self.names();
            let [day] = names.as_slice() else { panic!("{names:?}") };
            let says = |row: &str| {
                let row: Value = serde_json::from_str(row).unwrap();
                let more = [&row["request"], &row["why"]].into_iter().find(|one| !one.is_null());
                let what = row["what"].as_str().unwrap().to_owned();
                more.map_or_else(|| what.clone(), |more| format!("{what} {more}").replace('"', ""))
            };
            self.read(day).lines().map(says).collect()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            drop(fs::remove_dir_all(&self.0));
        }
    }

    const TODAY: &str = "allowed.2026-12-25.jsonl";
    /// Rows as this build writes them. Never change it once a release wrote such rows: what is
    /// added gets a sample of its own beside this one.
    const FORMAT_1: &str = include_str!("record/format-1.jsonl");

    fn desk() -> Target {
        Target { machine: MachineId::from_random([7; 16]), agent: None, name: "desk".to_owned() }
    }

    #[test]
    fn format_1_is_written_as_it_always_was() {
        let bypass = BypassId::from_parts(1, 2);
        let (all, one) = (
            desk(),
            Target {
                agent: Some(AgentId::from_parts(1, 3)),
                name: "Claude on desk (fix-login)".to_owned(),
                ..desk()
            },
        );
        let mut request = wanted(3, 4, bash("rm -rf build\nls"));
        request.want.needs.push(WantNeed::Bypass);
        let text = |text: &str| Untrusted::new(text.to_owned());
        request.want.why =
            vec![WantReason { rule: text("wipes"), text: text("It wipes."), about: None }];
        let rows = [
            Row::Began { bypass, target: &all, time: Some(Duration::from_hours(1)) },
            Row::Began { bypass, target: &one, time: None },
            Row::Allowed { bypass, request: &request },
            Row::Ended { bypass, target: &all, why: End::TurnedOff, calls: 1 },
        ];
        let written: String = rows.iter().map(|row| row.line(NOW).unwrap()).collect();
        assert_eq!(written, FORMAT_1);
    }

    #[test]
    fn a_reason_keeps_its_word() {
        for (why, word) in [
            (End::TurnedOff, "turned_off"),
            (End::Time, "time"),
            (End::Replaced, "replaced"),
            (End::There, "there"),
            (End::NotShown, "not_shown"),
            (End::TooOld, "too_old"),
            (End::AgentEnded, "agent_ended"),
            (End::Unpaired, "unpaired"),
            (End::NoRecord, "no_record"),
            (End::Nobody, "nobody"),
            (End::Stopped, "stopped"),
        ] {
            assert_eq!(why.word(), word);
        }
    }

    #[test]
    fn whatever_an_agent_wrote_is_one_line_that_shows_all_of_it() {
        for words in [
            "a\nb",
            "\u{1b}[2J",
            "\u{9b}2J",
            "\u{202e}abc",
            "\u{7f}",
            "\u{200b}",
            "“é” 漢 \u{1f600}",
        ] {
            let request = wanted(1, 1, bash(words));
            let line = Row::Allowed { bypass: BypassId::from_parts(1, 2), request: &request }
                .line(NOW)
                .unwrap();
            let line = line.strip_suffix('\n').unwrap();
            assert!(line.chars().all(is_seen), "{line}");
            let read: Value = serde_json::from_str(line).unwrap();
            let shows = json!([{ "what": "command", "text": words }]);
            assert_eq!(read["want"]["shows"], shows, "{line}");
        }
    }

    #[test]
    fn each_day_has_a_file_of_its_own_for_this_user_alone() {
        let folder = Folder::new();
        let record = Record::new(&folder.0);
        let target = desk();
        let bypass = BypassId::from_parts(1, 2);
        let row = Row::Began { bypass, target: &target, time: None };
        record.opens(NOW).unwrap();
        assert_eq!(folder.read(TODAY), "", "nothing is said before it happens");
        for _ in 0..2 {
            record.write(&row, NOW).unwrap();
        }
        let tomorrow = WallTime(NOW.0 + DAY);
        record.write(&row, tomorrow).unwrap();
        assert_eq!(folder.read(TODAY), row.line(NOW).unwrap().repeat(2));
        assert_eq!(folder.read("allowed.2026-12-26.jsonl"), row.line(tomorrow).unwrap());
        assert_eq!(record.file(tomorrow), folder.0.join("allowed.2026-12-26.jsonl"));
        #[cfg(unix)]
        assert_eq!(rustix::fs::stat(folder.0.join(TODAY)).unwrap().st_mode & 0o777, 0o600);
        // Another run goes on in the same file.
        Record::new(&folder.0).write(&row, NOW).unwrap();
        assert_eq!(folder.read(TODAY), row.line(NOW).unwrap().repeat(3));
        // One that somebody removed takes no row along.
        fs::remove_file(folder.0.join(TODAY)).unwrap();
        record.write(&row, NOW).unwrap();
        assert_eq!(folder.read(TODAY), row.line(NOW).unwrap());
    }

    #[test]
    fn a_row_that_was_cut_off_stays_and_the_next_one_begins_a_line() {
        let folder = Folder::new();
        fs::write(folder.0.join(TODAY), "{\"format\":2}\n{\"format\":1,\"at").unwrap();
        let target = desk();
        let row = Row::Began { bypass: BypassId::from_parts(1, 2), target: &target, time: None };
        let record = Record::new(&folder.0);
        record.write(&row, NOW).unwrap();
        let line = row.line(NOW).unwrap();
        let read = format!("{{\"format\":2}}\n{{\"format\":1,\"at\n{line}");
        assert_eq!(folder.read(TODAY), read);
    }

    #[test]
    fn what_cannot_be_written_is_said() {
        let folder = Folder::new();
        let target = desk();
        let row = Row::Began { bypass: BypassId::from_parts(1, 2), target: &target, time: None };
        let record = Record::new(&folder.0.join("gone"));
        assert_eq!(record.opens(NOW).unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(record.write(&row, NOW).unwrap_err().kind(), io::ErrorKind::NotFound);
        // It goes on once that is mended.
        fs::create_dir_all(folder.0.join("gone")).unwrap();
        record.write(&row, NOW).unwrap();
        assert_eq!(folder.read(&format!("gone/{TODAY}")), row.line(NOW).unwrap());
    }

    #[test]
    fn a_file_goes_after_thirty_days_and_nothing_else_does() {
        let folder = Folder::new();
        let others = ["allowed.2026-11-24", "allowed.jsonl", "allowed.soon.jsonl", "roster.json"];
        let days = ["2020-01-01", "2026-11-24", "2026-11-25", "2026-12-25", "2027-01-01"];
        let named = |day: &str| format!("{BEGINS}{day}{ENDS}");
        for name in days.map(named).iter().map(String::as_str).chain(others) {
            fs::write(folder.0.join(name), "x").unwrap();
        }
        Record::new(&folder.0).forgets(NOW);
        let mut stay = days[2..].iter().map(|day| named(day)).collect::<Vec<_>>();
        stay.extend(others.map(str::to_owned));
        stay.sort_unstable();
        assert_eq!(folder.names(), stay);
        Record::new(&folder.0.join("gone")).forgets(NOW);
    }
}
