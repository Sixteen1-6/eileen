use super::super::super::uv::{MAX_ANSWER_BYTES, PypiInstall, check_list};
use super::*;

/// The Pythons on a computer, as uv lists them.
const PYTHONS: &str = r#"[
    {"key": "cpython-3.14.2-macos-aarch64-none", "version": "3.14.2",
     "variant": "default", "implementation": "cpython", "arch": "aarch64"},
    {"key": "cpython-3.12.3-macos-aarch64-none", "version": "3.12.3",
     "variant": "default", "implementation": "cpython", "arch": "aarch64"},
    {"key": "cpython-3.11.9-macos-aarch64-none", "version": "3.11.9",
     "variant": "default", "implementation": "cpython", "arch": "aarch64"}]"#;
/// What uv says of the files of the server's package.
const FILES: &str = "Name: resolve-mcp\nFiles:\n  ../../../bin/resolve-mcp\n  resolve_mcp/a.py\n";
/// Why no version of a package is for a Python.
const NO_FIT: &str = "error: No solution found when resolving dependencies\n";
const NO_WHEEL: &str = "hint: Wheels are required for `zod` because building from source is off\n";

/// The packages that the server needs.
fn needed() -> String {
    let checksum = format!("    --hash=sha256:{}", "0a".repeat(32));
    format!("pydantic==2.14.4 \\\n{checksum} \\\n{checksum}\nresolve-mcp==1.2.0 \\\n{checksum}\n")
}

fn list() -> PypiInstall {
    check_list(needed().as_bytes(), ID, VERSION).unwrap()
}

/// What comes after a command of uv's that ended well and wrote this to stdout.
fn said(step: Step, stdout: &str) -> Step {
    let mut run = to_run(step);
    for piece in stdout.as_bytes().chunks(1000) {
        run.stdout(piece);
    }
    run.ended(WELL)
}

/// What comes after one that failed and wrote this to stderr.
fn failed(step: Step, stderr: &str) -> Step {
    let mut run = to_run(step);
    run.stderr(stderr.as_bytes());
    run.ended(Ended::Exited(Some(1)))
}

/// The five commands, each about to run.
fn asked() -> Step {
    begin(plan("pypi"), approval())
}

fn worked_out() -> Step {
    said(asked(), PYTHONS)
}

fn listed() -> Write {
    to_write(said(worked_out(), &needed()))
}

fn environment() -> Step {
    listed().done(Ok(()))
}

fn packages() -> Step {
    said(environment(), "")
}

fn files() -> Step {
    said(packages(), "")
}

/// What a command is given besides the switches that all of them have, and its time.
fn command(step: Step) -> (Run, String) {
    let run = to_run(step);
    let args = run.args.join(" ");
    let switches = "--no-config --no-python-downloads --no-progress --color never ";
    let own = args.strip_prefix(switches).unwrap().to_owned();
    assert_eq!(run.program, "uv");
    (run, own)
}

#[test]
fn a_server_on_pypi_is_installed_step_by_step() {
    let (run, args) = command(asked());
    assert_eq!(args, "python list --only-installed --output-format json");
    assert_eq!((run.time_ns, &*run.stdin), (120_000_000_000, ""));

    let (run, args) = command(worked_out());
    assert_eq!(
        args,
        "pip compile --python cpython-3.14.2-macos-aarch64-none --index-url \
         https://pypi.org/simple --only-binary :all: --generate-hashes --no-header --no-annotate -"
    );
    assert_eq!((run.time_ns, &*run.stdin), (120_000_000_000, "resolve-mcp==1.2.0\n"));

    let write = listed();
    assert_eq!(write.files(), [(Path::new(FOLDER).join("requirements.txt"), &*needed())]);

    let (run, args) = command(environment());
    assert_eq!(args, "venv --no-project --python cpython-3.14.2-macos-aarch64-none env");
    assert_eq!((run.time_ns, &*run.stdin), (120_000_000_000, ""));

    let (run, args) = command(packages());
    assert_eq!(
        args,
        "pip install --python env --index-url https://pypi.org/simple --only-binary :all: \
         --require-hashes --link-mode copy -r requirements.txt"
    );
    assert_eq!((run.time_ns, &*run.stdin), (600_000_000_000, ""));

    let (run, args) = command(files());
    assert_eq!(args, "pip show --files --python env resolve-mcp");
    assert_eq!((run.time_ns, &*run.stdin), (120_000_000_000, ""));

    let mut start = Path::new(FOLDER).join("env");
    start.extend(["bin", "resolve-mcp"]);
    let setting = McpServerConfig {
        registry_id: "io.github.ana/resolve@1.2.0".to_owned(),
        package_type: PackageType::Pypi,
        version: VERSION.to_owned(),
        command: start.to_str().unwrap().to_owned(),
        args: Vec::new(),
        digest: list().digest,
        job_kinds: vec![JobKind::ComputerUse, JobKind::General],
        rung: Rung::AppMcp,
        observes: ObservedSource::Web,
    };
    let ask = said(files(), FILES);
    let Step::Ask(first) = &ask else { panic!("{ask:?}") };
    assert_eq!((&first.setting, first.time_ns), (&setting, 120_000_000_000));
    let done = told(told(ask, &[BEGUN, &older(&["goto"])]), &[]);
    let tools = names(&["goto"]);
    assert_eq!(done, Step::Done(Box::new(Installed { setting, tools, skipped: Vec::new() })));
}

/// Of 300 servers, one that has no files for Python 3.13 has them for 3.12.
#[test]
fn an_older_python_is_tried_when_a_package_is_not_made_for_the_newest() {
    let older = failed(worked_out(), NO_FIT);
    let (run, args) = command(older);
    assert!(args.starts_with("pip compile --python cpython-3.12.3-macos-aarch64-none "), "{args}");
    assert_eq!(run.stdin, "resolve-mcp==1.2.0\n");
    let oldest = failed(Step::Run(run), NO_WHEEL);
    let write = to_write(said(oldest, &needed()));
    let (_, args) = command(write.done(Ok(())));
    assert_eq!(args, "venv --no-project --python cpython-3.11.9-macos-aarch64-none env");

    for (first, then, failure) in [
        (NO_FIT, NO_WHEEL, InstallFailure::NoFit),
        (NO_WHEEL, NO_FIT, InstallFailure::NeedsBuilding),
    ] {
        let ended = failed(failed(failed(worked_out(), first), then), then);
        assert_eq!(ended, Step::Failed(failure), "what was wrong with the newest");
    }
    let offline = failed(failed(worked_out(), NO_FIT), "  cause: client error (Connect)\n");
    assert_eq!(offline, Step::Failed(InstallFailure::Offline(Source::Pypi)));
}

#[test]
fn an_install_needs_a_uv_that_knows_a_python() {
    for how in [Ended::NotStarted, Ended::TimedOut, Ended::Exited(Some(2)), Ended::Exited(None)] {
        let mut run = to_run(asked());
        run.stdout(PYTHONS.as_bytes());
        assert_eq!(run.ended(how), Step::Failed(InstallFailure::NoUv), "{how:?}");
    }
    assert_eq!(failed(asked(), NO_FIT), Step::Failed(InstallFailure::NoUv));
    let (full, denied) = if cfg!(windows) { (112, 5) } else { (28, 13) };
    for (code, why) in [(full, InstallFailure::DiskFull), (denied, InstallFailure::NotAllowed)] {
        let cache =
            format!("error: Failed to initialize cache at `/a`\n  cause: x (os error {code})");
        assert_eq!(failed(asked(), &cache), Step::Failed(why));
    }
    assert_eq!(said(asked(), "uv 0.4.0"), Step::Failed(InstallFailure::NoUv));
    assert_eq!(said(asked(), "[]"), Step::Failed(InstallFailure::NoPython));
}

#[test]
fn an_install_ends_with_a_uv_that_fails() {
    let code = if cfg!(windows) { 112 } else { 28 };
    let full = format!("error: x\n  cause: No space left on device (os error {code})\n");
    for (how, stderr, failure) in [
        (Ended::NotStarted, "", InstallFailure::NoUv),
        (Ended::TimedOut, "error: x\n", InstallFailure::TooSlow(Source::Pypi)),
        (Ended::Exited(Some(2)), &full, InstallFailure::DiskFull),
        (Ended::Exited(None), "", InstallFailure::Other),
    ] {
        for step in [worked_out(), environment(), packages(), files()] {
            let mut run = to_run(step);
            for piece in stderr.as_bytes().chunks(9) {
                run.stderr(piece);
            }
            run.stdout(needed().as_bytes());
            assert_eq!(run.ended(how), Step::Failed(failure.clone()), "{how:?}");
        }
    }
    let ended = listed().done(Err(io::ErrorKind::PermissionDenied));
    assert_eq!(ended, Step::Failed(InstallFailure::NotAllowed));
}

#[test]
fn a_list_that_is_refused_is_not_installed() {
    let other = needed().replace("mcp==1.2.0", "mcp==1.3.0");
    let elsewhere = format!("--index-url https://example.com/simple\n{}", needed());
    for list in ["", &other, &elsewhere] {
        assert_eq!(said(worked_out(), list), Step::Failed(InstallFailure::NoList), "{list}");
    }
    let too_large = " ".repeat(MAX_ANSWER_BYTES + 1);
    let refused = Step::Failed(InstallFailure::Refused(LockRefusal::TooLarge));
    assert_eq!(said(worked_out(), &too_large), refused);
}

#[test]
fn a_server_without_a_program_cannot_be_started() {
    let refused = Step::Failed(InstallFailure::Refused(LockRefusal::NoEntryPoint));
    assert_eq!(said(files(), "Name: resolve-mcp\nFiles:\n  resolve_mcp/a.py\n"), refused);
    // A virus scanner removed it, say.
    let again = to_ask(said(files(), FILES)).ended(Ended::NotStarted);
    let gone = to_ask(again).ended(Ended::NotStarted);
    assert_eq!(gone, Step::Failed(InstallFailure::Other), "not for want of Node.js");
}

#[test]
fn what_uv_writes_without_an_end_is_not_kept() {
    let mut run = to_run(worked_out());
    let piece = vec![b'x'; 1024 * 1024];
    for _ in 0..6 {
        run.stdout(&piece);
        run.stderr(&piece);
    }
    let Task::Uv(_, heard) = &run.task else { panic!("it is uv's") };
    let kept = MAX_ANSWER_BYTES + 1;
    assert_eq!((heard.stdout.len(), heard.stderr.len()), (kept, kept));
}
