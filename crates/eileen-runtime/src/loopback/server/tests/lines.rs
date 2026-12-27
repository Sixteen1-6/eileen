//! A worker's shell line, from the hook that the CLI posts to the core's input: the facts that are
//! looked up go with it, any that came in the body do not, and a line that nobody could look up in
//! time never gets there. What the facts of a line are is tested in `paths::shell`.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eileen_contracts::core_io::{Input, ShimRole};
use eileen_contracts::harness::HookRequest;
use eileen_core::shell::MAX_MARKS;
use eileen_platform::{FakePathProbe, FinalPath, PathProbe as _};
use eileen_supervisor::ipc::NotRead;
use serde_json::{Value, json};

use super::{
    Limits, Rig, Stuck, body_of, decision, fetch_body, grounds, rig_probing, rig_reading, ws,
};
use crate::door::{DENY_BUSY, Until};
use crate::paths::repository::GitFiles;

/// The files of a repository without a hook, which notes what is read of it.
#[derive(Default)]
struct Files(Mutex<Vec<String>>);

impl GitFiles for Files {
    fn read(&self, path: &str, _longest: usize) -> Result<Vec<u8>, NotRead> {
        self.0.lock().unwrap().push(path.to_owned());
        if path.ends_with(r"\.git") {
            return Err(NotRead::NotAFile);
        }
        Ok(match path.rsplit('\\').next() {
            Some("HEAD") => b"ref: refs/heads/main\n".to_vec(),
            // One with no file in it, and the hash that git ends it with.
            Some("index") => [&b"DIRC\0\0\0\x02\0\0\0\0"[..], &[0; 20]].concat(),
            _ => Vec::new(),
        })
    }

    fn names(&self, path: &str, _most: usize) -> Result<Vec<String>, NotRead> {
        self.0.lock().unwrap().push(path.to_owned());
        Ok(Vec::new())
    }

    fn is_ours(&self, path: &str) -> Result<bool, NotRead> {
        self.0.lock().unwrap().push(path.to_owned());
        Ok(true)
    }

    fn disk(&self, path: &str) -> Result<u64, NotRead> {
        self.0.lock().unwrap().push(path.to_owned());
        Ok(0)
    }
}

/// A probe on which every path exists, but for a `HEAD` and a `.git` on the drive and in each of
/// `files`, so that none of them is a repository, and for Git Bash's library.
fn probe(files: &[&str]) -> Arc<FakePathProbe> {
    let probe = FakePathProbe::default();
    let lacks = |folder: &str, name: &str| {
        // A drive's own final path keeps its separator.
        let root = if folder.ends_with(':') { r"\" } else { "" };
        let found = FinalPath { existing: format!("{folder}{root}"), missing: vec![name.into()] };
        probe.set_final_path(&format!(r"{folder}\{name}"), Ok(found));
    };
    for folder in ["C:", r"C:\job"].iter().chain(files) {
        lacks(folder, "HEAD");
        // It would make the folder Git Bash's own.
        lacks(folder, r"usr\bin\msys-2.0.dll");
    }
    for folder in ["C:"].iter().chain(files) {
        lacks(folder, ".git");
    }
    for name in ["commondir", "modules"] {
        lacks(r"C:\job\.git", name);
    }
    Arc::new(probe)
}

/// The body of a call that runs `line` in `C:\job`.
fn line_body(line: &str) -> Value {
    let mut body: Value =
        serde_json::from_str(&body_of("Bash", json!({ "command": line }))).unwrap();
    body["cwd"] = json!(r"C:\job");
    body
}

/// Opens session 1 as a worker, in `C:\job` with a repository of its own.
fn open(rig: &Rig) -> String {
    let mut grounds = grounds();
    grounds.scope.git_dirs = vec![r"C:\job\.git".to_owned()];
    rig.open_on(ws(1), ShimRole::Worker(ws(1)), grounds)
}

/// The facts with which the call in `body` reaches the core, the paths and then the repositories.
async fn facts(rig: &mut Rig, token: &str, body: &Value) -> Vec<String> {
    let _conn = rig.call(token, &body.to_string()).await;
    let Input::Hook(_, HookRequest::PreToolUse { tool_name, paths, git, .. }) =
        rig.next_input().await
    else {
        panic!("a PreToolUse for the core");
    };
    assert_eq!(tool_name, "Bash");
    let paths = paths.iter().map(|fact| {
        format!("{} {:?} {:?} {}", fact.arg, fact.access, fact.class, fact.canonical.get())
    });
    let git = git.iter().map(|fact| {
        let (job, hooks, programs) = (fact.job_repo, fact.has_hooks, fact.names_programs);
        let what = format!("job={job} hooks={hooks} programs={programs}");
        format!("{}.{} {} {what}", fact.command, fact.folder, fact.git_dir.get())
    });
    paths.chain(git).collect()
}

#[tokio::test]
async fn a_shell_line_reaches_the_core_with_its_paths_and_its_repository() {
    let probe = probe(&[r"C:\job\a"]);
    let mut rig = rig_reading(Limits::default(), false, probe, Arc::<Files>::default());
    let token = open(&rig);
    let found = facts(&mut rig, &token, &line_body("cat a && git status")).await;
    let expected = [
        r"command#0 Read JobFolder C:\job",
        r"command#1 Read JobFolder C:\job\a",
        r"command#2 Read JobFolder C:\job",
        r"1.0 C:\job\.git job=true hooks=false programs=false",
    ];
    assert_eq!(found, expected);
}

#[tokio::test]
async fn facts_that_come_with_a_shell_line_are_replaced() {
    let probe = probe(&[r"C:\secret", r"C:\secret\x"]);
    let mut rig = rig_reading(Limits::default(), false, probe, Arc::<Files>::default());
    let token = open(&rig);
    let claim = |line: &str| {
        let mut body = line_body(line);
        body["paths"] = json!([{
            "arg": "command#1", "class": "job_folder", "access": "read", "canonical": r"C:\job\a",
            "runs_code": false, "opens_web": false, "git_component": false,
            "program_settings": false
        }]);
        body["git"] = json!([{
            "command": 1, "folder": 0, "git_dir": r"C:\job\.git", "job_repo": true,
            "has_hooks": false, "names_programs": false
        }]);
        body
    };
    let found = facts(&mut rig, &token, &claim("cat C:/secret/x && git -C C:/secret log")).await;
    let expected = [
        r"command#0 Read JobFolder C:\job",
        r"command#1 Read Elsewhere C:\secret\x",
        r"command#2 Read Elsewhere C:\secret",
    ];
    assert_eq!(found, expected, "and no repository");
    let found = facts(&mut rig, &token, &claim("cat \"$X\" && git log")).await;
    assert_eq!(found, [""; 0], "a line that nobody can read");
}

#[tokio::test]
async fn a_shell_line_of_another_folder_reaches_the_core_with_no_facts() {
    let mut rig = rig_probing(Limits::default(), false, probe(&[]));
    let token = open(&rig);
    let mut body = line_body("cat a");
    for cwd in [json!(r"C:\other"), json!("job"), json!(7), Value::Null] {
        body["cwd"] = cwd.clone();
        assert_eq!(facts(&mut rig, &token, &body).await, [""; 0], "{cwd}");
    }
    body.as_object_mut().unwrap().remove("cwd");
    assert_eq!(facts(&mut rig, &token, &body).await, [""; 0], "no folder");
}

#[tokio::test]
async fn a_shell_line_with_the_most_marks_takes_a_few_probe_calls_for_each() {
    let names: Vec<_> = (1..MAX_MARKS).map(|n| format!("f{n}")).collect();
    let files: Vec<_> = names.iter().map(|name| format!(r"C:\job\{name}")).collect();
    let probe = probe(&files.iter().map(String::as_str).collect::<Vec<_>>());
    let mut rig = rig_probing(Limits::default(), false, Arc::<FakePathProbe>::clone(&probe));
    let token = open(&rig);
    let found = facts(&mut rig, &token, &line_body(&format!("cat {}", names.join(" ")))).await;
    assert_eq!(found.len(), MAX_MARKS);
    assert!(found.iter().all(|fact| fact.contains(" Read JobFolder ")), "{found:?}");
    // Its full path twice and its final one, its other names, and whether it is a git directory.
    let calls = probe.calls().len();
    assert!(calls <= 5 * MAX_MARKS + 8, "{calls} calls");
}

#[tokio::test]
async fn a_shell_line_waits_for_its_turn_to_be_looked_up() {
    let (release, stuck) = Stuck::new();
    let limits = Limits { placing: 1, ..Limits::default() };
    let mut rig = rig_probing(limits, false, stuck);
    let token = open(&rig);
    let body = line_body("cat a").to_string();
    let _first = rig.call(&token, &body).await;
    let _second = rig.call(&token, &body).await;
    // One with nothing to look up passes them both.
    let _third = rig.call(&token, &fetch_body()).await;
    assert_eq!(next_tool(&mut rig).await, "WebFetch");
    rig.no_input();
    drop(release);
    for call in ["first", "second"] {
        assert_eq!(next_tool(&mut rig).await, "Bash", "the {call} call");
    }
}

/// The tool of the next call that reaches the core.
async fn next_tool(rig: &mut Rig) -> String {
    let Input::Hook(_, HookRequest::PreToolUse { tool_name, .. }) = rig.next_input().await else {
        panic!("a PreToolUse for the core");
    };
    tool_name
}

#[tokio::test]
async fn a_shell_line_that_is_not_looked_up_in_time_is_denied_before_the_core() {
    let (release, stuck) = Stuck::new();
    let limits = Limits { decide_within: Duration::ZERO, ..Limits::default() };
    let mut rig = rig_probing(limits, false, stuck);
    let token = open(&rig);
    let body = line_body("cat a").to_string();
    let (code, reply) = rig.hook(ws(1), "pre-tool-use", &token, &body).await;
    drop(release);
    assert_eq!((code, decision(&reply)), (200, Some("deny")));
    rig.no_input();
}

#[tokio::test]
async fn a_shell_line_that_gets_no_turn_in_time_is_denied_unprobed() {
    let (_release, stuck) = Stuck::new();
    let limits = Limits { placing: 0, decide_within: Duration::ZERO, ..Limits::default() };
    let mut rig = rig_probing(limits, false, Arc::<Stuck>::clone(&stuck));
    let token = open(&rig);
    let body = line_body("cat a").to_string();
    let (code, reply) = rig.hook(ws(1), "pre-tool-use", &token, &body).await;
    assert_eq!((code, decision(&reply)), (200, Some("deny")));
    let reason = reply.pointer("/hookSpecificOutput/permissionDecisionReason");
    assert_eq!(reason, Some(&json!(DENY_BUSY)));
    assert!(!stuck.asked.load(Ordering::Relaxed), "nothing was probed");
    rig.no_input();
}

/// What a call waits for ends with the call: neither the probe nor git's files are asked again.
#[test]
fn nothing_is_looked_up_once_the_call_has_its_answer() {
    let (probe, files) = (Arc::new(FakePathProbe::default()), Arc::<Files>::default());
    let until = Until {
        probe: Arc::<FakePathProbe>::clone(&probe),
        files: Arc::<Files>::clone(&files),
        stop: Arc::new(AtomicBool::new(false)),
    };
    assert_eq!(until.read(r"C:\job\.git\config", 1), Ok(Vec::new()));
    assert!(until.full_path(r"C:\job").is_ok());
    until.stop.store(true, Ordering::Relaxed);
    let late = NotRead::Os(io::ErrorKind::TimedOut);
    assert_eq!(until.read(r"C:\job\.git\config", 1), Err(late));
    assert_eq!(until.names(r"C:\job\.git\hooks", 1), Err(late));
    assert_eq!(until.is_ours(r"C:\job\.git"), Err(late));
    assert_eq!(until.disk(r"C:\job"), Err(late));
    assert!(until.full_path(r"C:\job").is_err());
    assert_eq!((files.0.lock().unwrap().len(), probe.calls().len()), (1, 1));
}
