//! An app in a process of its own, under a name of its own: a copy of this test binary, started
//! through `eileen_supervisor::spawn`, which serves one fake app. Each of its windows holds a field
//! that has the focus, in which [`MARKED`] is marked.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use eileen_dbus_linux::testing::PrivateBus;
use eileen_supervisor::{Child, ChildSpec, spawn};
use tokio::io::{AsyncBufReadExt as _, BufReader};
use tokio::time::timeout;

use super::{app_nodes, marked};
use crate::fake::{App, ROOT, Reference};

/// Where the copy finds the bus. Set, it makes [`a_copy_serves_its_app`] serve one.
const BUS: &str = "EILEEN_TEST_APP_BUS";
/// How often its app answers, or nothing.
const ANSWERS: &str = "EILEEN_TEST_APP_ANSWERS";
/// What is marked in the field of its windows.
pub(super) const MARKED: &str = "marked here";
/// Its windows, one a line: whether it is active, and its title. A title with a tab in it is two:
/// the second is the window's once somebody has read the marked text.
const WINDOWS: &str = "EILEEN_TEST_APP_WINDOWS";
/// What the copy prints before its app's unique name, after the test harness's own words on the
/// same line.
const SAYS: &str = "fake app at ";
/// How long the copy may take to say it, so that it fails by itself within nextest's 30 s.
const WITHIN: Duration = Duration::from_secs(20);

/// The copy, killed as this drops, a panicking test's included, and then its folder removed.
pub(super) struct Program {
    child: Child,
    _folder: Folder,
    name: String,
}

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ignored = std::fs::remove_dir_all(&self.0);
    }
}

impl Program {
    /// Starts a program with the file name `exe`, whose app is on `bus` with these windows and
    /// answers `answers` times, or always. The copy is a hard link where the folder allows one.
    pub(super) async fn start(
        bus: &PrivateBus,
        exe: &str,
        windows: &[(bool, &str)],
        answers: Option<u32>,
    ) -> Self {
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR"));
        let folder = Folder(folder.join(format!("{}-{exe}", std::process::id())));
        let _ignored = std::fs::remove_dir_all(&folder.0);
        std::fs::create_dir_all(&folder.0).unwrap();
        let (this, exe) = (std::env::current_exe().unwrap(), folder.0.join(exe));
        if std::fs::hard_link(&this, &exe).is_err() {
            std::fs::copy(&this, &exe).unwrap();
        }
        let windows: Vec<_> =
            windows.iter().map(|(active, title)| format!("{active} {title}")).collect();
        let test = "grounding::processes::a_copy_serves_its_app";
        let spec = ChildSpec::new("test.grounding", exe)
            .args(["--exact", test, "--nocapture", "--test-threads=1"])
            .envs([
                (BUS, bus.address().to_owned()),
                (WINDOWS, windows.join("\n")),
                (ANSWERS, answers.map(|answers| answers.to_string()).unwrap_or_default()),
            ]);
        let mut child = spawn(&spec).unwrap();
        let mut lines = BufReader::new(child.take_stdout().unwrap()).lines();
        let said = async {
            loop {
                let line = lines.next_line().await.unwrap().expect("the copy says its app's name");
                if let Some((_, name)) = line.split_once(SAYS) {
                    return name.to_owned();
                }
            }
        };
        let name = timeout(WITHIN, said).await.expect("the copy says its app's name in time");
        Self { child, _folder: folder, name }
    }

    pub(super) fn root(&self) -> Reference {
        (self.name.clone(), ROOT.try_into().unwrap())
    }

    pub(super) fn pid(&self) -> u32 {
        self.child.id().unwrap()
    }
}

/// In a [`Program`] this serves the app until it is killed. Anywhere else there is nothing to do.
#[test]
fn a_copy_serves_its_app() {
    let Ok(address) = std::env::var(BUS) else { return };
    let windows = std::env::var(WINDOWS).unwrap();
    let windows: Vec<_> = windows
        .lines()
        .map(|line| line.split_once(' ').unwrap())
        .map(|(active, title)| (active == "true", title))
        .collect();
    let answers = std::env::var(ANSWERS).unwrap().parse().ok();
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    runtime.block_on(async {
        let app = App::at(&address).await;
        let field = marked(MARKED);
        for (path, mut node) in app_nodes(&app, &windows, answers) {
            if path != ROOT {
                (node.children, node.child_count) = (app.references(&["/field"]), 1);
            }
            if let Some((name, later)) = node.name.clone().split_once('\t') {
                node.later = Some((Arc::clone(&field.read), later.to_owned(), node.states.clone()));
                node.name = name.to_owned();
            }
            app.add(&path, node).await;
        }
        app.add("/field", field).await;
        println!("{SAYS}{}", app.name());
        std::future::pending::<()>().await;
    });
}
