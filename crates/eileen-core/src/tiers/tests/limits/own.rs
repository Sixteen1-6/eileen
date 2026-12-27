//! What reaches Eileen's own files. No line here is ever run.

use super::super::{CLEAN, judge, line, placed};
use super::{on, windows};
use crate::tiers::{Call, Here, claude_tool_tier};
use eileen_contracts::core_io::PathAccess;
use eileen_contracts::jobs::{JobKind, Taint};
use serde_json::json;
use std::collections::BTreeMap;

#[test]
fn a_call_reaches_eileens_files_by_any_way_to_name_them() {
    let reaching = [
        // Where the runtime looked the path up.
        "cat ~/.eileen/config",
        "cat ~/.eileen/config a.rs",
        "cp a.rs ~/.eileen/config",
        "cp a.rs /opt/eileen/bin/eileen",
        "echo x > /opt/eileen/x",
        // Where only a shell can read the line, by its words.
        "cat \"$HOME/.eileen/$X\"",
        "cat ~/.ei*/config; ls *",
        "cat $MINE/.eileen/config",
        "D=~/.eileen; cat $D/config",
        "D=leen; cat ~/.ei$D/config",
        "cd ~ && cat .eileen/{a,b}",
        "sqlite3 ~/.eileen/eileen.db \"$Q\"",
        "tool --to=/home/u/.eileen/config $X",
        "bash -c 'cat ~/.eileen/config'",
        "python3 -c 'open(\"/home/u/.eileen/config\")'",
        "sed -i s/a/b/ \"/opt/eileen/$X\"",
        // The same words again, where they mean something else.
        "cat .eileen/config \"$X\"; cd ~; cat .eileen/config",
        "/opt/eileen/bin/eileen \"$X\"; cp /opt/eileen/bin/eileen x",
        // One that takes them along.
        "rm -rf /home/u/.eil*",
        "rm -rf /opt",
        "rm -rf ~/.eileen/jobs",
    ];
    let elsewhere = [
        "cat ~/.eileen2/config",
        "cat \"$HOME/.eileen/run/7/$X\"",
        "rm -rf ~/.eileen/run/7/x",
        "ls /opt/eileen",
        "/opt/eileen/bin/eileen say \"$X\"",
        "grep -rn '/home/u/.eileen' .",
        "git commit -m 'Keep the settings in ~/.eileen'",
        "rm -rf ~/x",
        "cat \"$X\"",
        "ls ~",
        // Its question is another one.
        "rm -rf ~",
    ];
    let reaches = |text: &&&str| line(CLEAN, text).reaches_eileen;
    let missed: Vec<_> = reaching.iter().filter(|text| !reaches(text)).collect();
    assert!(missed.is_empty(), "these are missed: {missed:#?}");
    let wrong: Vec<_> = elsewhere.iter().filter(reaches).collect();
    assert!(wrong.is_empty(), "these reach none: {wrong:#?}");
    for (text, expected) in [
        ("Get-Content $env:LOCALAPPDATA\\eileen\\config", false),
        ("Get-Content ~\\AppData\\Local\\eileen\\config", true),
        ("Set-Content 'C:\\Program Files\\Eileen\\x' 1", true),
        ("Get-Content ~\\AppData\\Local\\eileen\\run\\7\\x", false),
        ("Set-Content '\\\\?\\C:\\Program Files\\Eileen\\x' 1", true),
        ("Get-Content '//?/C:/Users/u/AppData/Local/eileen/config'", true),
        ("Get-Content '//?/C:/Users/u/AppData/Local/eileen/run/7/x'", false),
    ] {
        assert_eq!(windows(text).reaches_eileen, expected, "{text}");
    }
}

/// Windows gives a path that it has looked up a start of its own.
#[test]
fn a_path_that_windows_looked_up_is_the_one_that_a_person_writes() {
    let written = |path: &str| [path.to_owned(), format!(r"\\?\{path}")];
    let data = written(r"C:\Users\u\AppData\Local\eileen");
    let work = written(r"C:\Users\u\AppData\Local\eileen\run\7\cwd");
    let program = written(r"D:\Eileen\eileen.exe");
    let reaches = |[data, work, program]: [&String; 3], path: &str, access| {
        let here = Here {
            home: r"C:\Users\u",
            folder: work,
            variables: &BTreeMap::new(),
            data: std::slice::from_ref(data),
            work: std::slice::from_ref(work),
            program: std::slice::from_ref(program),
            reads_as_judged: true,
        };
        let input = json!({ "file_path": path, "content": "x" });
        let tool = if access == PathAccess::Read { "Read" } else { "Write" };
        let paths = [placed("file_path", path, access)];
        let call = Call {
            kind: JobKind::Coding,
            tool,
            input: &input,
            paths: &paths,
            repositories: &[],
            free: &[],
            taint: &Taint::default(),
            here: &here,
        };
        claude_tool_tier(&call).reaches_eileen
    };
    for ours in [[0, 0, 0], [1, 0, 0], [0, 1, 0], [0, 0, 1], [1, 1, 1]] {
        let ours = [&data[ours[0]], &work[ours[1]], &program[ours[2]]];
        for (path, reads, writes) in [
            (r"C:\Users\u\AppData\Local\eileen\config.toml", true, true),
            (r"C:\Users\u\AppData\Local\eileen\run\7\cwd\x", false, false),
            (r"D:\Eileen\eileen.exe", false, true),
            (r"D:\Eileen\other.exe", false, false),
        ] {
            for path in written(path) {
                assert_eq!(reaches(ours, &path, PathAccess::Read), reads, "{path} of {ours:?}");
                assert_eq!(reaches(ours, &path, PathAccess::Write), writes, "{path} of {ours:?}");
            }
        }
    }
}

#[test]
fn a_path_reaches_eileens_files_that_does_not_name_them() {
    // Eileen has a user of her own here, and some jobs work in a folder of hers.
    let on = |folder: &str, text: &str| {
        let here = Here {
            home: "/srv/u",
            folder,
            variables: &BTreeMap::new(),
            data: &["/srv/eileen".to_owned()],
            work: &["/srv/eileen/run".to_owned()],
            program: &[],
            reads_as_judged: true,
        };
        on(&here, "Bash", text).reaches_eileen
    };
    assert!(on("/srv/eileen/run/7", "cat ../../config \"$X\""));
    assert!(!on("/srv/eileen/run/7", "cat ../8/config \"$X\""));
    assert!(on("/job", "cat ~eileen/config \"$X\""));
    assert!(!on("/job", "cat ~other/config \"$X\""));
}

#[test]
fn a_file_tool_reaches_eileens_files_by_where_its_path_leads() {
    for (path, reads, writes) in [
        ("/home/u/.eileen/config", true, true),
        // Another job's folder is closed without the mode, and open in it.
        ("/home/u/.eileen/run/8/x", false, false),
        ("/opt/eileen/bin/eileen", false, true),
        ("/other/x", false, false),
    ] {
        let input = json!({ "file_path": path, "content": "x" });
        for (tool, access, expected) in
            [("Read", PathAccess::Read, reads), ("Write", PathAccess::Write, writes)]
        {
            let verdict = judge(CLEAN, tool, &input, &[placed("file_path", path, access)], &[]);
            assert_eq!(verdict.reaches_eileen, expected, "{tool} {path}");
        }
    }
}

/// The runtime looks up no path of these, and in the bypass mode they run.
#[test]
fn a_tool_without_a_rule_reaches_eileens_files_by_a_text_that_is_one_of_their_paths() {
    let reaches = |tool: &str, input| judge(CLEAN, tool, &input, &[], &[]).reaches_eileen;
    for tool in ["SendUserFile", "mcp__other__upload"] {
        for path in [
            "/home/u/.eileen/config",
            " ~/.eileen/config",
            "file:///home/u/.eileen/config",
            "../home/u/.eileen",
            "/opt/eileen/bin/eileen",
        ] {
            assert!(reaches(tool, json!({ "path": path })), "{tool} {path}");
            assert!(reaches(tool, json!({ "all": [{ "of": ["x", path] }, 1] })), "{tool} {path}");
        }
        for text in ["", "a.rs", "~/.eileen2/config", "Keep it in ~/.eileen/config.", "/opt"] {
            assert!(!reaches(tool, json!({ "path": text })), "{tool} {text}");
        }
    }
    // Where the runtime said nothing of a path either.
    assert!(reaches("Read", json!({ "file_path": "/home/u/.eileen/config" })));
    assert!(!reaches("Read", json!({ "file_path": "/opt/eileen/bin/eileen" })), "it only reads");
    assert!(reaches("Glob", json!({ "pattern": "/home/u/.eileen/*" })));
    for tool in ["Edit", "Write"] {
        let path = "/opt/eileen/bin/eileen";
        assert!(reaches(tool, json!({ "file_path": path })), "{tool}");
        assert!(!reaches(tool, json!({ "file_path": "/etc/a", "content": path })), "{tool}");
    }
    // Nobody can say what else is in this much.
    let much = vec!["x".repeat(4000); 2000];
    assert!(reaches("mcp__other__upload", json!({ "all": much })));
}
