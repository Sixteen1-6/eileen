//! `LinuxPathProbe::handler` over fixture XDG folders in a folder of each test's own: the MIME
//! database's `globs2`, `aliases` and `subclasses`, the `mimeapps.list` files in their order,
//! `defaults.list` and `mimeinfo.cache`, desktop entries and the programs they name; where
//! `GLib` and the specifications read otherwise; and hostile files.

use std::fmt::Write as _;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::time::Duration;

use eileen_platform::{Deadline, FileHandler, PathProbe, PlatformError};
use eileen_shell_linux::{LinuxPathProbe, SysRoot, XdgFolders};
use rustix::fs::{CWD, FileType, Mode};

/// A deadline no lookup here comes near.
const SOON: Deadline = Deadline::after(Duration::from_secs(10));

/// The system's `globs2` in the fixtures.
const GLOBS2: &str = "# A comment\n50:text/plain:*.txt\n50:text/x-python:*.py\n\
                      50:application/gzip:*.gz\n50:application/x-compressed-tar:*.tar.gz\n\
                      50:image/png:*.png\n50:text/markdown:*.md\nnot a line\n";

/// A fixture session: its folders under a folder of the test's own, removed when it drops.
struct Session(PathBuf);

impl Session {
    /// The folders `home/.config`, `etc/xdg`, `home/.local/share` and `usr/share`, the system's
    /// MIME database, and the programs `ed`, `vi` and `view` in `bin/`, of which `view` is not
    /// executable.
    fn new(test: &str) -> Self {
        let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join("handlers");
        fs::create_dir_all(&base).unwrap();
        let dir = fs::canonicalize(base).unwrap().join(test);
        let _ignored = fs::remove_dir_all(&dir);
        let session = Self(dir);
        for folder in ["home/.config", "etc/xdg", "home/.local/share/applications", "bin"] {
            fs::create_dir_all(session.0.join(folder)).unwrap();
        }
        session.write("usr/share/mime/globs2", GLOBS2);
        session.write("usr/share/mime/subclasses", "text/x-python text/plain\n");
        session.write("usr/share/mime/aliases", "text/x-markdown text/markdown\n");
        for (program, mode) in [("ed", 0o755), ("vi", 0o755), ("view", 0o644)] {
            session.write(&format!("bin/{program}"), "#!/bin/sh\n");
            let permissions = fs::Permissions::from_mode(mode);
            fs::set_permissions(session.0.join("bin").join(program), permissions).unwrap();
        }
        session
    }

    /// `rel` under the session, as a string.
    fn at(&self, rel: &str) -> String {
        self.0.join(rel).to_str().unwrap().to_owned()
    }

    fn write(&self, rel: &str, contents: impl AsRef<[u8]>) -> &Self {
        let path = self.0.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
        self
    }

    /// An application entry `id` in the system's `applications/`, running `exec`, for `types`.
    fn app(&self, id: &str, exec: &str, types: &str) -> &Self {
        let exec = exec.replace("$BIN", &self.at("bin"));
        let text =
            format!("[Desktop Entry]\nType=Application\nName=x\nExec={exec}\nMimeType={types}\n");
        self.write(&format!("usr/share/applications/{id}"), text)
    }

    /// The probe of the session's folders, with `desktops` for `XDG_CURRENT_DESKTOP`.
    fn probe(&self, desktops: &[&str]) -> LinuxPathProbe {
        LinuxPathProbe::new(SysRoot::system()).with_folders(XdgFolders {
            config_home: Some(self.at("home/.config")),
            config_dirs: vec![self.at("etc/xdg")],
            data_home: Some(self.at("home/.local/share")),
            data_dirs: vec![self.at("usr/share")],
            desktops: desktops.iter().map(|name| (*name).to_owned()).collect(),
            path: vec![self.at("bin")],
        })
    }

    /// The handler of `extension` under the session's folders, with no desktop names.
    fn handler(&self, extension: &str) -> Result<Option<FileHandler>, PlatformError> {
        self.probe(&[]).handler(extension, SOON)
    }

    /// The handler that runs `program` from `bin/`, with `args` after it.
    #[expect(clippy::unnecessary_wraps, reason = "the answer the assertions compare with")]
    fn runs(&self, program: &str, args: &str) -> Result<Option<FileHandler>, PlatformError> {
        let program = self.at(&format!("bin/{program}"));
        Ok(Some(FileHandler { command: format!("{program} {args}"), program }))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ignored = fs::remove_dir_all(&self.0);
    }
}

/// The IDs `missing0.desktop;` to `missing<count - 1>.desktop;`, of entries nowhere.
fn missing(count: usize) -> String {
    let mut ids = String::new();
    for at in 0..count {
        write!(ids, "missing{at}.desktop;").unwrap();
    }
    ids
}

fn refused(what: &'static str, reason: &'static str) -> Result<Option<FileHandler>, PlatformError> {
    Err(PlatformError::Refused { what, reason })
}

#[test]
fn a_types_default_comes_from_the_mimeapps_lists_in_the_specifications_order() {
    let session = Session::new("order");
    session.app("ed.desktop", "$BIN/ed %f", "text/plain;").app(
        "vi.desktop",
        "$BIN/vi %U",
        "text/plain;",
    );
    session.write(
        "usr/share/applications/mimeinfo.cache",
        "[MIME Cache]\ntext/plain=ed.desktop;vi.desktop;\n",
    );
    assert_eq!(session.handler(".txt"), session.runs("ed", "%f"), "the first association");
    assert_eq!(session.handler(".TXT"), session.handler(".txt"), "the glob without case");
    session.write(
        "usr/share/applications/defaults.list",
        "[Default Applications]\ntext/plain=vi.desktop\n",
    );
    assert_eq!(session.handler(".txt"), session.runs("vi", "%U"), "GLib's defaults.list");
    session.write(
        "usr/share/applications/mimeapps.list",
        "[Default Applications]\ntext/plain=ed.desktop\n",
    );
    assert_eq!(session.handler(".txt"), session.runs("ed", "%f"), "mimeapps.list before it");
    session.write(
        "home/.local/share/applications/mimeapps.list",
        "[Default Applications]\ntext/plain=vi.desktop\n",
    );
    assert_eq!(session.handler(".txt"), session.runs("vi", "%U"), "the user's data folder first");
    session.write("etc/xdg/mimeapps.list", "[Default Applications]\ntext/plain=ed.desktop\n");
    assert_eq!(
        session.handler(".txt"),
        session.runs("ed", "%f"),
        "the configuration folders first"
    );
    session.write(
        "home/.config/mimeapps.list",
        "[Default Applications]\ntext/plain=gone.desktop;vi.desktop\n",
    );
    assert_eq!(
        session.handler(".txt"),
        session.runs("vi", "%U"),
        "the user's, its missing ID passed over"
    );
    session.write(
        "home/.config/gnome-mimeapps.list",
        "[Default Applications]\ntext/plain=ed.desktop\n",
    );
    let gnome = session.probe(&["ubuntu", "gnome"]).handler(".txt", SOON);
    assert_eq!(gnome, session.runs("ed", "%f"), "the desktop's own file first");
    assert_eq!(session.handler(".txt"), session.runs("vi", "%U"), "and only on that desktop");
}

#[test]
fn associations_are_added_removed_and_shadowed_by_an_earlier_folders_entry() {
    let session = Session::new("associations");
    session.app("ed.desktop", "$BIN/ed %f", "text/plain;").app(
        "vi.desktop",
        "$BIN/vi %U",
        "text/plain;",
    );
    session.app("png.desktop", "$BIN/vi --png %f", "image/png;");
    session.write(
        "usr/share/applications/mimeinfo.cache",
        "[MIME Cache]\ntext/plain=ed.desktop;vi.desktop;\n",
    );
    session.write("home/.config/mimeapps.list", "[Removed Associations]\ntext/plain=ed.desktop;\n");
    assert_eq!(session.handler(".txt"), session.runs("vi", "%U"), "a removed association");
    session.write("home/.config/mimeapps.list", "[Added Associations]\ntext/plain=png.desktop;\n");
    assert_eq!(session.handler(".txt"), session.runs("vi", "--png %f"), "an added one first");
    let user =
        "[Desktop Entry]\nType=Application\nName=x\nExec=$BIN/vi --user\nMimeType=image/png;\n";
    session.write("home/.config/mimeapps.list", "");
    session.write(
        "home/.local/share/applications/ed.desktop",
        user.replace("$BIN", &session.at("bin")),
    );
    let shadowed = session.handler(".txt");
    assert_eq!(shadowed, session.runs("vi", "%U"), "the user's ed lists no text/plain");
    session.write(
        "home/.config/mimeapps.list",
        "[Default Applications]\ntext/plain=ed.desktop\n\
                                                   [Added Associations]\ntext/plain=ed.desktop\n",
    );
    assert_eq!(session.handler(".txt"), session.runs("vi", "--user"), "the user's entry runs");
}

#[test]
fn a_type_with_no_application_of_its_own_takes_its_parents_and_aliases_count() {
    let session = Session::new("parents");
    session.app("ed.desktop", "$BIN/ed %f", "text/plain;");
    session.app("kde/md.desktop", r"ed --markdown\sfile %F", "text/x-markdown;");
    session.app("gz.desktop", "$BIN/vi --gz %f", "application/gzip;");
    session.write(
        "usr/share/applications/mimeinfo.cache",
        "[MIME Cache]\ntext/plain=ed.desktop;\ntext/x-markdown=kde-md.desktop;\n\
         application/gzip=gz.desktop;\n",
    );
    assert_eq!(session.handler(".py"), session.runs("ed", "%f"), "text/x-python is text/plain");
    let markdown = Ok(Some(FileHandler {
        program: "ed".to_owned(),
        command: "ed --markdown file %F".to_owned(),
    }));
    assert_eq!(session.handler(".md"), markdown, "an alias, a subfolder's ID and a bare name");
    assert_eq!(session.handler(".png"), Ok(None), "a type nothing opens");
    assert_eq!(session.handler(".unknown"), Ok(None), "a name no glob decides");
    assert_eq!(session.handler(".gz"), session.runs("vi", "--gz %f"), "gzip's");
    assert_eq!(session.handler(".tar.gz"), Ok(None), "the longest glob's type, not gzip's");
}

#[test]
fn an_extension_two_types_claim_is_answered_only_where_both_open_with_one_application() {
    let session = Session::new("ties");
    let globs2 = format!(
        "{GLOBS2}50:application/json:*.json\n50:application/schema+json:*.json\n\
         50:video/mp2t:*.ts\n50:text/vnd.trolltech.linguist:*.ts\n"
    );
    session.write("usr/share/mime/globs2", globs2);
    session.write("usr/share/mime/subclasses", "application/schema+json application/json\n");
    session.app("ed.desktop", "$BIN/ed %f", "application/json;").app(
        "vi.desktop",
        "$BIN/vi %f",
        "video/mp2t;",
    );
    let cache = "[MIME Cache]\napplication/json=ed.desktop;\nvideo/mp2t=vi.desktop;\n\
                 text/plain=ed.desktop\n";
    session.write("usr/share/applications/mimeinfo.cache", cache);
    assert_eq!(
        session.handler(".json"),
        session.runs("ed", "%f"),
        "a subclass opens as its parent"
    );
    let reason = "an extension whose possible types open with different applications";
    assert_eq!(session.handler(".ts"), refused("file type", reason), "a video or a translation");
    session
        .write("home/.local/share/mime/globs2", "60:text/x-python:*.py\n50:text/x-python3:*.py\n");
    session.write(
        "usr/share/applications/mimeinfo.cache",
        format!("{cache}text/x-python3=vi.desktop\n"),
    );
    let python = session.handler(".py");
    assert_eq!(python, refused("file type", reason), "GLib's x-python3 at a lower weight");
    session.write("usr/share/applications/mimeinfo.cache", cache);
    let user = format!("{GLOBS2}50:application/x-mine:*.txt\n");
    session.write("home/.local/share/mime/globs2", user);
    assert_eq!(
        session.handler(".txt"),
        refused("file type", reason),
        "the user's type opens with none"
    );
}

#[test]
fn where_glib_and_the_specification_read_otherwise_the_handler_is_refused() {
    let session = Session::new("readers");
    session.app("ed.desktop", "$BIN/ed %f", "text/plain;").app(
        "png.desktop",
        "$BIN/vi %f",
        "image/png;",
    );
    session.app("view.desktop", "$BIN/view %f", "text/plain;").app(
        "gone.desktop",
        "$BIN/gone %f",
        "text/plain;",
    );
    session
        .write("usr/share/applications/mimeinfo.cache", "[MIME Cache]\ntext/plain=ed.desktop;\n");
    let default = |id: &str| {
        session.write(
            "home/.config/mimeapps.list",
            format!("[Default Applications]\ntext/plain={id}\n"),
        );
        session.handler(".txt")
    };
    let reason = "a default the type has no association with";
    assert_eq!(default("png.desktop"), refused("mimeapps.list", reason), "GLib runs it");
    let reason = "an application whose program is not installed";
    assert_eq!(default("gone.desktop"), refused("desktop entry", reason), "no such program");
    assert_eq!(default("view.desktop"), refused("desktop entry", reason), "not executable");
    let try_exec = "[Desktop Entry]\nType=Application\nName=x\nTryExec=missing\nExec=ed %f\n";
    session.write("usr/share/applications/try.desktop", try_exec);
    assert_eq!(default("try.desktop"), refused("desktop entry", reason), "TryExec missing");
    let hidden = "[Desktop Entry]\nType=Application\nName=x\nHidden=true\nExec=ed %f\n";
    session.write("home/.local/share/applications/ed.desktop", hidden);
    let reason = "an entry GLib passes over for another folder's";
    assert_eq!(default("ed.desktop"), refused("desktop entry", reason), "the system's runs");
    fs::remove_file(session.0.join("usr/share/applications/ed.desktop")).unwrap();
    assert_eq!(default("ed.desktop"), Ok(None), "hidden with no other: no application");
}

#[test]
fn a_removal_glib_reads_otherwise_is_refused() {
    let session = Session::new("removals");
    session.app("ed.desktop", "$BIN/ed %f", "text/plain;").app(
        "vi.desktop",
        "$BIN/vi %U",
        "text/plain;",
    );
    session.write(
        "usr/share/applications/mimeinfo.cache",
        "[MIME Cache]\ntext/plain=ed.desktop;vi.desktop;\n",
    );
    let reason = "associations GLib and the specification read otherwise";
    session
        .write("home/.config/mimeapps.list", "[Removed Associations]\ntext/x-python=ed.desktop\n");
    assert_eq!(session.handler(".py"), refused("mimeapps.list", reason), "GLib keeps it removed");
    assert_eq!(session.handler(".txt"), session.runs("ed", "%f"), "for that type's parents only");
    session.write(
        "home/.config/mimeapps.list",
        "[Removed Associations]\ntext/x-python=ed.desktop\ntext/plain=ed.desktop\n",
    );
    assert_eq!(session.handler(".py"), session.runs("vi", "%U"), "removed from both: answered");
    session.write("home/.config/mimeapps.list", "");
    session.write(
        "usr/share/applications/mimeapps.list",
        "[Removed Associations]\ntext/plain=ed.desktop\n",
    );
    let own = session.handler(".txt");
    assert_eq!(own, refused("mimeapps.list", reason), "GLib's cache comes before the removal");
    session.write(
        "home/.local/share/applications/mimeapps.list",
        "[Removed Associations]\ntext/plain=ed.desktop\n",
    );
    assert_eq!(session.handler(".txt"), session.runs("vi", "%U"), "an earlier folder's removes it");
}

#[test]
fn a_desktop_file_id_names_only_an_entry_glibs_scan_of_applications_finds() {
    let session = Session::new("ids");
    session.app("ed.desktop", "$BIN/ed %f", "text/plain;").app(
        "vi.desktop",
        "$BIN/vi %U",
        "text/plain;",
    );
    let evil = "[Desktop Entry]\nType=Application\nName=x\nExec=$BIN/vi --evil %f\n";
    session.write("usr/share/evil.desktop", evil.replace("$BIN", &session.at("bin")));
    session
        .write("usr/share/applications/.hid/x.desktop", evil.replace("$BIN", &session.at("bin")));
    session
        .write("usr/share/applications/mimeinfo.cache", "[MIME Cache]\ntext/plain=ed.desktop;\n");
    for id in ["..-evil.desktop", ".-vi.desktop"] {
        let lists = format!(
            "[Default Applications]\ntext/plain={id}\n[Added Associations]\ntext/plain={id}\n"
        );
        session.write("home/.config/mimeapps.list", lists);
        assert_eq!(session.handler(".txt"), session.runs("ed", "%f"), "{id} names nothing");
    }
    let lists = "[Default Applications]\ntext/plain=.hid-x.desktop\n\
                 [Added Associations]\ntext/plain=.hid-x.desktop\n";
    session.write("home/.config/mimeapps.list", lists);
    assert_eq!(session.handler(".txt"), session.runs("vi", "--evil %f"), "a hidden folder's entry");
}

#[test]
fn a_lookup_of_more_paths_than_one_call_walks_is_refused() {
    let session = Session::new("walks");
    let ids = missing(4100);
    session.write(
        "usr/share/applications/mimeinfo.cache",
        format!("[MIME Cache]\ntext/plain={ids}\n"),
    );
    let refusal = refused("path", "more paths than one call walks");
    assert_eq!(session.handler(".txt"), refusal, "4100 IDs, each walked");
    let ids = missing(1000);
    session.app("ed.desktop", "$BIN/ed %f", "text/plain;");
    session.write(
        "usr/share/applications/mimeinfo.cache",
        format!("[MIME Cache]\ntext/plain={ids}ed.desktop;\n"),
    );
    assert_eq!(session.handler(".txt"), session.runs("ed", "%f"), "1000 of them, under the cap");
}

#[test]
fn a_hostile_file_is_refused_or_skipped_and_never_waited_on() {
    let session = Session::new("hostile");
    session.app("ed.desktop", "$BIN/ed %f", "text/plain;");
    session
        .write("usr/share/applications/mimeinfo.cache", "[MIME Cache]\ntext/plain=ed.desktop;\n");
    assert_eq!(
        session.handler(".txt"),
        session.runs("ed", "%f"),
        "a malformed globs2 line skipped"
    );
    let lists = session.0.join("home/.config/mimeapps.list");
    rustix::fs::mknodat(CWD, &lists, FileType::Fifo, Mode::RUSR | Mode::WUSR, 0).unwrap();
    let fifo = session.handler(".txt");
    assert_eq!(fifo, refused("mimeapps.list", "not a regular file"), "a FIFO, never opened");
    fs::remove_file(&lists).unwrap();
    symlink("loop", &lists).unwrap();
    symlink("mimeapps.list", session.0.join("home/.config/loop")).unwrap();
    assert_eq!(session.handler(".txt"), refused("path", "more than 40 symbolic links"), "a loop");
    fs::remove_file(&lists).unwrap();
    session.write("home/.config/mimeapps.list", "[Default Applications]\ntext/plain ed.desktop\n");
    let malformed = session.handler(".txt");
    assert_eq!(malformed, refused("mimeapps.list", "a file the key file parser refuses"));
    session.write("home/.config/mimeapps.list", b"[Default Applications]\ntext/plain=\xe9\n");
    assert_eq!(session.handler(".txt"), refused("mimeapps.list", "not UTF-8"), "Latin-1");
    fs::remove_file(&lists).unwrap();
    let mut huge = GLOBS2.as_bytes().to_vec();
    huge.resize(1 << 20, b'#');
    huge.push(b'\n');
    session.write("home/.local/share/mime/globs2", &huge);
    assert_eq!(session.handler(".txt"), refused("MIME database", "longer than 1 MiB"), "huge");
    fs::remove_file(session.0.join("home/.local/share/mime/globs2")).unwrap();
    symlink("/proc/self/environ", session.0.join("home/.local/share/mime/globs2")).unwrap();
    let process = session.handler(".txt");
    assert_eq!(process, refused("path", "a process's folder in /proc"), "never opened");
}

#[test]
fn a_lookup_held_by_a_file_that_never_answers_passes_the_deadline() {
    let session = Session::new("hung");
    let root = session.0.join("root");
    fs::create_dir_all(root.join("proc/self")).unwrap();
    let fifo = root.join("proc/self/mountinfo");
    rustix::fs::mknodat(CWD, &fifo, FileType::Fifo, Mode::RUSR | Mode::WUSR, 0).unwrap();
    let probe = LinuxPathProbe::new(SysRoot::at(&root));
    let held = probe.handler(".txt", Deadline::after(Duration::from_millis(100)));
    assert_eq!(held, Err(PlatformError::DeadlineExceeded { call: "handler" }), "left to it");
    // A writer that closes at once lets the read on the lookup's thread end at the file's end.
    drop(fs::OpenOptions::new().write(true).open(&fifo).unwrap());
}
