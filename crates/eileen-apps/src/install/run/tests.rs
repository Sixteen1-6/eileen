mod pypi;

use std::collections::BTreeSet;
use std::io;
use std::path::Path;

use eileen_contracts::config::McpServerConfig;
use eileen_contracts::core_io::Rung;
use eileen_contracts::ids::Untrusted;
use eileen_contracts::jobs::{JobKind, ObservedSource};
use eileen_contracts::learn::PackageType;
use eileen_contracts::tools::apps::McpToolName;
use eileen_contracts::tools::worker::{RegistryPackage, RegistryServer};
use serde_json::{Value, json};

use super::super::failure::{InstallFailure, Source};
use super::super::lock::{LockRefusal, NpmInstall, SkippedScripts, check_lock, ci_args};
use super::super::platform::Platform;
use super::super::{InstallPlan, plan_install, tree_args};
use super::{
    Approval, Ask, Ended, Installed, MAX_READ_BYTES, Read, Run, ServerRung, Step, Task, Tree,
    Write, ask, begin,
};

const FOLDER: &str = "/eileen/mcp/resolve/1.2.0";
const ID: &str = "resolve-mcp";
const VERSION: &str = "1.2.0";
const WELL: Ended = Ended::Exited(Some(0));
/// What Node.js answers on a Mac.
const MAC: &str = "darwin arm64\n";
/// What npm says of a file that it could not write.
const LEFT_OUT: &str = "npm warn tar TAR_ENTRY_ERROR ENOSPC: no space left on device, write\n";
/// What a server answers when Eileen begins to talk to it in the older protocols, and in the newest.
const BEGUN: &str = r#"{"jsonrpc":"2.0","id":0,"result":{"protocolVersion":"2025-11-25","capabilities":{"tools":{}},"serverInfo":{"name":"resolve-mcp","version":"1.2.0"}}}"#;
const FOUND: &str = r#"{"jsonrpc":"2.0","id":"server-discover-probe-1","result":{"supportedVersions":["2026-07-28"],"capabilities":{"tools":{}}}}"#;

fn plan(registry: &str) -> InstallPlan {
    let text = |said: &str| Untrusted::new(said.to_owned());
    let package = RegistryPackage {
        registry_type: text(registry),
        identifier: text(ID),
        version: text(VERSION),
    };
    let server = RegistryServer {
        registry_id: "io.github.ana/resolve@1.2.0".to_owned(),
        name: text("io.github.ana/resolve"),
        namespace: "io.github.ana".to_owned(),
        from_app_vendor: false,
        status: text("active"),
        description: text(""),
        source_url: text(""),
        packages: vec![package],
    };
    plan_install(&server, FOLDER).unwrap()
}

fn approval() -> Approval {
    let job_kinds = vec![JobKind::General, JobKind::ComputerUse, JobKind::General];
    Approval { job_kinds, rung: ServerRung::AppMcp, observes: ObservedSource::Web }
}

/// What npm lists of a server that needs zod and, on a Mac, fsevents.
fn listed() -> Value {
    let package = |name: &str, version: &str| {
        json!({
            "version": version,
            "resolved": format!("https://registry.npmjs.org/{name}/-/{name}-{version}.tgz"),
            "integrity": format!("sha512-{}==", "x".repeat(86)),
        })
    };
    let mut own = package(ID, VERSION);
    own["bin"] = json!({ ID: "dist/index.js" });
    own["hasInstallScript"] = json!(true);
    own["dependencies"] = json!({ "zod": "^3.25.0" });
    own["optionalDependencies"] = json!({ "fsevents": "2.3.3" });
    let mut optional = package("fsevents", "2.3.3");
    optional["optional"] = json!(true);
    optional["os"] = json!(["darwin"]);
    json!({ "lockfileVersion": 3, "requires": true, "packages": {
        "": { "dependencies": { ID: VERSION } },
        "node_modules/resolve-mcp": own,
        "node_modules/zod": package("zod", "3.25.0"),
        "node_modules/fsevents": optional,
    } })
}

fn bytes(value: &Value) -> Vec<u8> {
    serde_json::to_vec(value).unwrap()
}

/// The same tree, checked on a Mac.
fn tree() -> NpmInstall {
    check_lock(&bytes(&listed()), ID, VERSION, FOLDER, &Platform::read(MAC).unwrap()).unwrap()
}

/// The server's own `package.json`.
fn own_file() -> Vec<u8> {
    bytes(&json!({ "name": ID, "version": VERSION, "bin": "./dist/index.js" }))
}

fn to_run(step: Step) -> Run {
    let Step::Run(run) = step else { panic!("{step:?}") };
    run
}

fn to_read(step: Step) -> Read {
    let Step::Read(read) = step else { panic!("{step:?}") };
    read
}

fn to_write(step: Step) -> Write {
    let Step::Write(write) = step else { panic!("{step:?}") };
    write
}

fn to_ask(step: Step) -> Ask {
    let Step::Ask(ask) = step else { panic!("{step:?}") };
    *ask
}

/// What a server that has these tools answers when it is asked for them, in the older protocols and
/// in the newest.
fn older(tools: &[&str]) -> String {
    listing(1, tools)
}

fn newest(tools: &[&str]) -> String {
    listing(0, tools)
}

fn listing(id: u64, tools: &[&str]) -> String {
    let tool = |name: &&str| json!({ "name": name, "inputSchema": { "type": "object" } });
    let tools: Vec<_> = tools.iter().map(tool).collect();
    json!({ "jsonrpc": "2.0", "id": id, "result": { "tools": tools } }).to_string()
}

fn names(names: &[&str]) -> BTreeSet<McpToolName> {
    names.iter().map(|name| McpToolName::new(*name).unwrap()).collect()
}

/// What comes after a server that writes these lines.
fn told(step: Step, lines: &[&str]) -> Step {
    let mut ask = to_ask(step);
    for line in lines {
        ask.stdout(line.as_bytes());
        ask.stdout(b"\n");
    }
    ask.ended(WELL)
}

/// What comes after the question to Node.js that got this answer.
fn answered(answer: &str) -> Step {
    let mut ask = to_run(begin(plan("npm"), approval()));
    ask.stdout(answer.as_bytes());
    ask.ended(WELL)
}

/// An install whose lockfile is about to be read.
fn worked_out() -> Read {
    to_read(to_run(answered(MAC)).ended(WELL))
}

/// One whose two files are about to be written.
fn checked() -> Write {
    to_write(worked_out().done(Some(&bytes(&listed()))))
}

/// One whose packages are about to be installed.
fn written() -> Run {
    to_run(checked().done(Ok(())))
}

/// One whose record is about to be read.
fn unpacked() -> Read {
    to_read(written().ended(WELL))
}

#[test]
fn an_approved_server_is_installed_step_by_step() {
    let plan = plan("npm");
    let path = |file: &str| Path::new(FOLDER).join(file);
    let mut ask = to_run(begin(plan.clone(), approval()));
    assert_eq!((ask.program, &*ask.args[0], ask.time_ns), ("node", "-p", 30_000_000_000));
    ask.stderr(b"(node:7) Warning: x\nnpm error code E404\n");
    ask.stdout(b"darwin ");
    ask.stdout(b"arm64\n");

    let mut work_out = to_run(ask.ended(WELL));
    assert_eq!((work_out.program, &work_out.args), ("npm", &tree_args(&plan)));
    assert_eq!(work_out.time_ns, 120_000_000_000);
    work_out.stderr(b"npm warn deprecated glob@7.2.3: old\n");

    let read = to_read(work_out.ended(WELL));
    assert_eq!(read.path, path("package-lock.json"));
    let (lock, tree) = (bytes(&listed()), tree());

    let write = to_write(read.done(Some(&lock)));
    let files =
        [(path("package.json"), &*tree.manifest), (path("package-lock.json"), &*tree.lockfile)];
    assert_eq!(write.files(), files, "npm installs from Eileen's own");

    let mut install = to_run(write.done(Ok(())));
    assert_eq!((install.program, &install.args), ("npm", &ci_args(FOLDER)));
    assert_eq!(install.time_ns, 600_000_000_000);
    install.stdout(LEFT_OUT.as_bytes());

    let read = to_read(install.ended(WELL));
    assert_eq!(read.path, path("node_modules/.package-lock.json"));
    let read = to_read(read.done(Some(&lock)));
    let own = path("node_modules").join(ID);
    assert_eq!(read.path, own.join("package.json"));

    let setting = McpServerConfig {
        registry_id: "io.github.ana/resolve@1.2.0".to_owned(),
        package_type: PackageType::Npm,
        version: VERSION.to_owned(),
        command: "node".to_owned(),
        args: vec![own.join("dist").join("index.js").to_str().unwrap().to_owned()],
        digest: tree.digest,
        job_kinds: vec![JobKind::ComputerUse, JobKind::General],
        rung: Rung::AppMcp,
        observes: ObservedSource::Web,
    };
    let mut ask = to_ask(read.done(Some(&own_file())));
    assert_eq!((&ask.setting, ask.time_ns), (&setting, 120_000_000_000));
    let first: Value = serde_json::from_str(&ask.first).unwrap();
    assert_eq!((&first["method"], ask.first.ends_with('\n')), (&json!("initialize"), true));
    assert!(ask.stdout(BEGUN.as_bytes()).unwrap().is_empty(), "the line has not ended");
    assert!(ask.stdout(b"\n").unwrap().contains("tools/list"));
    assert_eq!(ask.stdout(format!("{}\n", older(&["goto", "a b"])).as_bytes()), None);

    let again = to_ask(ask.ended(WELL));
    assert_eq!((&again.setting, again.time_ns), (&setting, 10_000_000_000));
    let first: Value = serde_json::from_str(&again.first).unwrap();
    assert_eq!(first["method"], "server/discover");
    let ended = told(Step::Ask(Box::new(again)), &[FOUND, &newest(&["cut", "goto"])]);
    let skipped = vec![SkippedScripts { name: ID.to_owned(), folder: own }];
    let tools = names(&["cut", "goto"]);
    assert_eq!(ended, Step::Done(Box::new(Installed { setting, tools, skipped })));
}

#[test]
fn a_server_for_web_pages_keeps_its_rung() {
    let observes = ObservedSource::Screen;
    let approval = Approval { rung: ServerRung::Dom, observes, ..approval() };
    let mut ask = to_run(begin(plan("npm"), approval));
    ask.stdout(MAC.as_bytes());
    let lock = bytes(&listed());
    let read = to_read(to_run(ask.ended(WELL)).ended(WELL));
    let install = to_run(to_write(read.done(Some(&lock))).done(Ok(())));
    let read = to_read(to_read(install.ended(WELL)).done(Some(&lock)));
    let ask = to_ask(read.done(Some(&own_file())));
    assert_eq!((ask.setting.rung, ask.setting.observes), (Rung::Dom, observes));
}

/// Without a platform Eileen cannot tell which packages the server needs.
#[test]
fn an_install_needs_a_node_js_that_says_what_it_runs_on() {
    let no_node = Step::Failed(InstallFailure::NoNode);
    for how in [Ended::NotStarted, Ended::TimedOut, Ended::Exited(Some(1)), Ended::Exited(None)] {
        let mut ask = to_run(begin(plan("npm"), approval()));
        ask.stdout(MAC.as_bytes());
        assert_eq!(ask.ended(how), no_node, "{how:?}");
    }
    let padded = |bytes: usize| format!("{:<bytes$}", "win32 x64");
    for answer in ["", "\n", "linux x64", "Now using v22\ndarwin arm64", &padded(129)] {
        assert_eq!(answered(answer), no_node, "{answer}");
    }
    assert_eq!(to_run(answered(&padded(128))).program, "npm");
    let mut ask = to_run(begin(plan("npm"), approval()));
    ask.stdout(b"darwin arm64 \xff");
    assert_eq!(ask.ended(WELL), no_node);
}

#[test]
fn an_answer_that_does_not_end_is_not_kept() {
    let mut ask = to_run(begin(plan("npm"), approval()));
    for _ in 0..100 {
        ask.stdout(&[b'x'; 100]);
    }
    let Task::Platform(kept) = &ask.task else { panic!("it asks for the platform") };
    assert_eq!(kept.len(), 129, "enough to see that it is too long");
}

#[test]
fn a_server_gets_what_it_needs_on_the_platform_of_the_users_node_js() {
    for (answer, packages) in [(MAC, 3), ("win32 x64\r\n", 2), ("linux x64 musl\n", 2)] {
        let read = to_read(to_run(answered(answer)).ended(WELL));
        let write = to_write(read.done(Some(&bytes(&listed()))));
        let Tree::Npm(tree) = write.tree else { panic!("it is npm's") };
        assert_eq!(tree.packages, packages, "{answer}");
    }
}

#[test]
fn an_install_ends_with_an_npm_that_fails() {
    for (how, stderr, failure) in [
        (Ended::NotStarted, "", InstallFailure::NoNpm),
        (Ended::TimedOut, "npm warn x\n", InstallFailure::TooSlow(Source::Npm)),
        (
            Ended::Exited(Some(1)),
            "npm error code ENOTFOUND\n",
            InstallFailure::Offline(Source::Npm),
        ),
        (Ended::Exited(Some(1)), "", InstallFailure::NoNpm),
        (Ended::Exited(None), "", InstallFailure::Other),
    ] {
        for mut run in [to_run(answered(MAC)), written()] {
            for piece in stderr.as_bytes().chunks(9) {
                run.stderr(piece);
            }
            assert_eq!(run.ended(how), Step::Failed(failure.clone()), "{how:?}");
        }
    }
}

/// To work out the tree, npm unpacks some packages into a folder of its own and removes it.
#[test]
fn a_file_that_npm_leaves_out_counts_only_where_it_installs() {
    let mut work_out = to_run(answered(MAC));
    work_out.stderr(LEFT_OUT.as_bytes());
    to_read(work_out.ended(WELL));
    let mut install = written();
    install.stderr(LEFT_OUT.as_bytes());
    assert_eq!(install.ended(WELL), Step::Failed(InstallFailure::Incomplete));
}

#[test]
fn a_tree_that_is_refused_is_not_installed() {
    let mut other = listed();
    other["packages"][""]["dependencies"][ID] = json!("1.3.0");
    let old = json!({ "lockfileVersion": 1, "dependencies": {} });
    for (lock, refusal) in [
        (None, LockRefusal::Unreadable),
        (Some(bytes(&old)), LockRefusal::OldNpm),
        (Some(bytes(&other)), LockRefusal::VersionMismatch),
        (Some(vec![b' '; MAX_READ_BYTES - 1]), LockRefusal::Unreadable),
        // The runner reads this much of a larger one.
        (Some(vec![b' '; MAX_READ_BYTES]), LockRefusal::TooLarge),
    ] {
        let ended = worked_out().done(lock.as_deref());
        assert_eq!(ended, Step::Failed(InstallFailure::Refused(refusal)));
    }
}

#[test]
fn npm_does_not_run_on_files_that_are_not_written() {
    let ended = checked().done(Err(io::ErrorKind::StorageFull));
    assert_eq!(ended, Step::Failed(InstallFailure::DiskFull));
}

/// Measured with npm 7 to 12: on a full disk npm ends with code 0 and leaves its record out.
#[test]
fn a_server_is_installed_only_once_npm_has_recorded_all_of_it() {
    let mut less = listed();
    less["packages"].as_object_mut().unwrap().remove("node_modules/fsevents");
    for record in [Some(bytes(&less)), Some(Vec::new()), None] {
        let ended = unpacked().done(record.as_deref());
        assert_eq!(ended, Step::Failed(InstallFailure::Incomplete));
    }
    to_read(unpacked().done(Some(&bytes(&listed()))));
}

/// npm's lockfile repeats what npmjs.org says of the package. The file is what the checksum is for.
#[test]
fn a_server_starts_as_its_own_file_says_whatever_npm_said() {
    let manifest = |data: Option<&Value>| {
        let read = to_read(unpacked().done(Some(&bytes(&listed()))));
        read.done(data.map(bytes).as_deref())
    };
    let ask = to_ask(manifest(Some(&json!({ "bin": { "other": "bin/other.js" } }))));
    let script = Path::new(FOLDER).join("node_modules").join(ID).join("bin").join("other.js");
    assert_eq!(ask.setting.args, [script.to_str().unwrap()]);
    let refused = Step::Failed(InstallFailure::Refused(LockRefusal::NoEntryPoint));
    assert_eq!(manifest(Some(&json!({ "name": ID }))), refused);
    assert_eq!(manifest(Some(&json!({ "bin": "../zod/index.js" }))), refused);
    assert_eq!(manifest(None), Step::Failed(InstallFailure::Incomplete));
}

/// An install whose server is about to start, with an install script that did not run or without.
fn put_in_place(script: bool) -> Step {
    let mut lock = listed();
    lock["packages"]["node_modules/resolve-mcp"]["hasInstallScript"] = json!(script);
    let write = to_write(worked_out().done(Some(&bytes(&lock))));
    let read = to_read(to_run(write.done(Ok(()))).ended(WELL));
    to_read(read.done(Some(&bytes(&lock)))).done(Some(&own_file()))
}

/// A server that names its tools in one of the two ways only has them in a session, which asks in
/// both too.
#[test]
fn what_a_server_names_in_either_way_counts() {
    let unknown = |id: &str| {
        format!(r#"{{"jsonrpc":"2.0","id":{id},"error":{{"code":-32601,"message":"No"}}}}"#)
    };
    let (not_older, not_newest) = (unknown("0"), unknown("\"server-discover-probe-1\""));
    let (a, b) = (older(&["a", "b"]), newest(&["b", "c"]));
    let (in_older, in_newest) = ([BEGUN, &a], [FOUND, &b]);
    for (first, second, tools) in [
        (&in_older[..], &in_newest[..], &["a", "b", "c"][..]),
        (&in_older, &[&not_newest], &["a", "b"]),
        (&in_older, &[], &["a", "b"]),
        (&in_older, &[FOUND], &["a", "b"]),
        (&[&not_older], &in_newest, &["b", "c"]),
        (&[], &in_newest, &["b", "c"]),
        (&[BEGUN], &in_newest, &["b", "c"]),
        (&[BEGUN, &older(&["no name"])], &[], &[]),
    ] {
        let Step::Done(installed) = told(told(put_in_place(false), first), second) else {
            panic!("it is installed: {first:?} {second:?}")
        };
        assert_eq!(installed.tools, names(tools), "{first:?} {second:?}");
    }
}

/// No session could use it.
#[test]
fn a_server_that_names_no_tools_is_not_installed() {
    let hows = [WELL, Ended::Exited(Some(1)), Ended::Exited(None), Ended::TimedOut];
    for (script, failure) in
        [(false, InstallFailure::NoTools), (true, InstallFailure::NeedsScripts)]
    {
        for how in hows {
            let again = to_ask(put_in_place(script)).ended(how);
            assert_eq!(to_ask(again).ended(how), Step::Failed(failure.clone()), "{how:?}");
        }
        for (first, second) in [
            (&["error: RESOLVE_KEY is not set"][..], &[][..]),
            (&[BEGUN], &[FOUND]),
            (&[BEGUN, &older(&[])], &[FOUND, &newest(&[])]),
        ] {
            let ended = told(told(put_in_place(script), first), second);
            assert_eq!(ended, Step::Failed(failure.clone()), "{first:?}");
        }
        let again = to_ask(put_in_place(script)).ended(Ended::NotStarted);
        let gone = to_ask(again).ended(Ended::NotStarted);
        assert_eq!(gone, Step::Failed(InstallFailure::NoNode), "Node.js was removed");
        let done = told(told(put_in_place(script), &[BEGUN, &older(&["goto"])]), &[]);
        let Step::Done(installed) = done else { panic!("it is installed") };
        assert_eq!(installed.skipped.len(), usize::from(script));
    }
}

/// `cache\mcp-tools.json` can be deleted, and a skill that names a tool would be refused from then
/// on.
#[test]
fn a_server_that_is_installed_can_be_asked_again() {
    let setting = to_ask(put_in_place(true)).setting;
    let first = ask(setting.clone());
    assert_eq!(to_ask(put_in_place(true)).first, to_ask(ask(setting.clone())).first);
    let again = told(first, &[BEGUN, &older(&["goto"])]);
    let done = Installed { setting: setting.clone(), tools: names(&["goto"]), skipped: Vec::new() };
    assert_eq!(told(again, &[]), Step::Done(Box::new(done)));
    assert_eq!(told(told(ask(setting), &[]), &[]), Step::Failed(InstallFailure::NoTools));
}
