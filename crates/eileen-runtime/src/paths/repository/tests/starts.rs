//! What git starts by itself in a repository: hooks and programs that its settings name, in the
//! repository and in its submodules, and everything about which nobody can be sure, which counts.

use eileen_platform::PathForm;

use super::{Computer, FORMS, NONE};
use crate::paths::repository::settings::MAX_CONFIG;
use crate::paths::repository::starts::{MAX_FOLDERS, MAX_HOOKS};

/// What is said of the job's own repository, with these words at the end.
fn own(more: &str) -> String {
    format!("~/job/.git job{more}")
}

/// What is said of the job's own repository with `text` in the file `file` of it.
fn with(form: PathForm, file: &str, text: &str) -> String {
    let mut computer = Computer::new(form);
    computer.write(&format!("~/job/.git/{file}"), text);
    computer.found("~/job")
}

const HOOKS_PATH: &str = "[core]\n\thooksPath = x\n";
const EXTERNAL: &str = "[diff]\n\texternal = x\n";

#[test]
fn hooks_and_what_may_name_them_are_seen() {
    let rows = [
        ("hooks/post-commit.sample", "x", ""),
        ("hooks/post-commit", "x", " hooks"),
        ("hooks/post-commit.sample.sh", "x", " hooks"),
        ("hooks/POST-COMMIT.SAMPLE", "x", " hooks"),
        // Microsoft's git runs these with every command, or with each that reads.
        ("hooks/pre-command", "x", " hooks programs"),
        ("hooks/Post-Command.exe", "x", " hooks programs"),
        ("hooks/read-object", "x", " hooks programs"),
        ("hooks/pre-command.sample", "x", ""),
        ("config", "", ""),
        ("config", HOOKS_PATH, " hooks"),
        ("config", "[include]\n\tpath = x\n", " hooks programs"),
        ("config", "[includeIf \"onbranch:x\"]\n\tpath = x\n", " hooks programs"),
        ("config", "[hook \"x\"]\n\tevent = pre-commit\n\tcommand = y\n", " hooks programs"),
        ("config.worktree", "[core]\n\tsparseCheckout = true\n", ""),
        ("config.worktree", HOOKS_PATH, " hooks"),
    ];
    for form in FORMS {
        for (file, text, more) in rows {
            assert_eq!(with(form, file, text), own(more), "{file} with {text:?} in {form:?}");
        }
        // Those of a worktree lie with its repository, and in a file of its own.
        for file in ["hooks/post-commit", "config", "worktrees/w/config.worktree"] {
            let mut computer = Computer::new(form);
            computer.worktree("~/job/tree").write(&format!("~/main/.git/{file}"), HOOKS_PATH);
            assert_eq!(computer.found("~/job/tree"), "~/main/.git/worktrees/w hooks", "{file}");
        }
    }
}

#[test]
fn programs_that_the_settings_name_are_seen() {
    let named = [
        // As nbstripout, nbdime and git-crypt install themselves.
        "[filter \"nbstripout\"]\n\tclean = \\\"/usr/bin/python3\\\" -m nbstripout\n",
        "[filter \"git-crypt\"]\n\tsmudge = \\\"git-crypt\\\" smudge\n",
        "[diff \"jupyternotebook\"]\n\tcommand = git-nbdiffdriver diff\n",
        "[diff \"ipynb\"]\n\ttextconv = \\\"/usr/bin/python3\\\" -m nbstripout -t\n",
        "[merge \"jupyternotebook\"]\n\tdriver = git-nbmergedriver merge %O %A %B %L %P\n",
        "[filter \"x\"]\n\tprocess = x\n",
        EXTERNAL,
        "[gpg]\n\tprogram = x\n",
        "[gpg \"ssh\"]\n\tprogram = x\n",
        "[gpg \"ssh\"]\n\tdefaultKeyCommand = x\n",
        "[core]\n\teditor = vi\n",
        "[gc]\n\trecentObjectsHook = x\n",
        "[alias]\n\tcredential-store = !./x\n",
        "[remote \"origin\"]\n\tpromisor = true\n",
        "[remote \"origin\"]\n\tpartialclonefilter = blob:none\n",
        "[extensions]\n\tpartialClone = origin\n",
        "[core]\n\tvirtualfilesystem = .git/hooks/virtual-filesystem\n",
        "[core]\n\tuseGvfsHelper = true\n",
    ];
    let harmless = [
        "[core]\n\trepositoryformatversion = 0\n\tfilemode = true\n\tbare = false\n\
         \tlogallrefupdates = true\n\tignorecase = true\n\tprecomposeunicode = true\n",
        "[remote \"origin\"]\n\turl = https://example.com/external/command.git\n\
         \tfetch = +refs/heads/*:refs/remotes/origin/*\n[branch \"main\"]\n\tremote = origin\n\
         \tmerge = refs/heads/main\n[submodule \"sub\"]\n\tactive = true\n\turl = ../sub\n",
        "[user]\n\tname = A\n\temail = a@example.com\n[commit]\n\tgpgSign = true\n\
         [filter \"x\"]\n\trequired = true\n[diff]\n\trenames = true\n",
        // Only a terminal, a fetch or a push starts these, or the environment turns them off.
        "[core]\n\tpager = less\n\tgitProxy = x\n\tfsmonitor = x\n[remote \"x\"]\n\tvcs = x\n",
    ];
    for form in FORMS {
        for text in named {
            assert_eq!(with(form, "config", text), own(" programs"), "{text:?} in {form:?}");
            let worktrees = with(form, "config.worktree", text);
            assert_eq!(worktrees, own(" programs"), "{text:?} of a worktree in {form:?}");
        }
        for text in harmless {
            assert_eq!(with(form, "config", text), own(""), "{text:?} in {form:?}");
        }
    }
}

#[test]
fn a_setting_is_seen_however_it_is_written() {
    let seen = [
        "[diff]external=x",
        "[DIFF] EXTERNAL = x",
        "[diff]\r\n\texternal = x\r\n",
        "\u{feff}[diff]\nexternal\t=x",
        "[core] [diff]\texternal = x",
        "[diff \"a]b\"] command = x",
        "[diff \"a\\\"]b\"]textconv=x",
        "[diff]\n\texternal",
        "[core]\n\tpager = \"a\\\nb\"\n[diff]\n\texternal = x",
        // These are none, but nobody works that out.
        "[core]\n\tpager = x\\\n external = y\n",
        "[core] # ] external = x\n",
        "[diff \"x] external = y\"]\n",
    ];
    let unseen = [
        "# external = x\n",
        "[core] ; external = x\n",
        "[core]\n\tpager = external = x\n",
        "[diff]\n\texternals = x\n",
        "[diff \"external\"]\n\tbinary = true\n",
    ];
    for form in FORMS {
        for (rows, more) in [(&seen[..], " programs"), (&unseen[..], "")] {
            for text in rows {
                assert_eq!(with(form, "config", text), own(more), "{text:?} in {form:?}");
            }
        }
    }
}

#[test]
fn only_the_filter_that_git_lfs_installs_is_let_through() {
    // As `git lfs install --local` writes it, with `--skip-smudge` and in earlier versions.
    let installed = [
        "[filter \"lfs\"]\n\tclean = git-lfs clean -- %f\n\tsmudge = git-lfs smudge -- %f\n\
         \tprocess = git-lfs filter-process\n\trequired = true\n",
        "[filter \"lfs\"]\r\n\tclean = git-lfs clean -- %f\r\n\tsmudge = git-lfs smudge --skip -- \
         %f\r\n\tprocess = git-lfs filter-process --skip\r\n\trequired = true\r\n",
        "[filter \"lfs\"]\n\tsmudge = git-lfs smudge %f\n\tclean = git-lfs clean %f\n\
         \tprocess = git-lfs filter\n[lfs]\n\trepositoryformatversion = 0\n",
        "[filter \"lfs\"]\n\tclean = git-lfs clean %f\n\tsmudge = git-lfs smudge --skip %f\n\
         \tprocess = git-lfs filter --skip\n",
    ];
    let other = [
        "[filter \"lfs\"]\n\tclean = ./git-lfs clean -- %f\n",
        "[filter \"lfs\"]\n\tclean = git-lfs clean -- %f; x\n",
        "[filter \"lfs\"]\n\tclean = git-lfs clean -- %f \\\n; x\n",
        "[filter \"lfs\"]clean=git-lfs clean -- %f]x\n",
        "[filter \"lfs\"]\n\tprocess = git-lfs filter-process x\n",
        "[filter \"lfs\"]\n\tprocess = x git-lfs filter-process\n",
        "[filter \"lfs\"]\n\tprocess\n",
        "[diff]\n\texternal = git-lfs filter\n",
        // With these git-lfs starts something else.
        "[lfs \"extension.x\"]\n\tclean = x %f\n\tpriority = 0\n",
        "[lfs \"customtransfer.x\"]\n\tpath = x\n",
        "[lfs]\n\tstandaloneTransferAgent = x\n",
        "[lfs \"https://example.com\"]\n\tstandalonetransferagent = x\n",
    ];
    for form in FORMS {
        for text in installed {
            assert_eq!(with(form, "config", text), own(""), "{text:?} in {form:?}");
        }
        for text in other {
            let more = if text.contains("path") { " hooks programs" } else { " programs" };
            assert_eq!(with(form, "config", text), own(more), "{text:?} in {form:?}");
        }
    }
}

/// A worker may write this file, but git-lfs takes no program from it, only where to fetch from.
#[test]
fn a_lfsconfig_names_no_program() {
    let text = "[lfs]\n\turl = https://example.com\n\tstandaloneTransferAgent = x\n\
                [lfs \"extension.x\"]\n\tclean = x\n\tpriority = 0\n";
    for form in FORMS {
        let mut computer = Computer::new(form);
        computer.write("~/job/.lfsconfig", text).write("~/job/sub/a", "x");
        for folder in ["~/job", "~/job/sub"] {
            assert_eq!(computer.found(folder), own(""), "{folder} in {form:?}");
        }
        // The same words in the repository's settings name some.
        assert_eq!(with(form, "config", text), own(" programs"), "{form:?}");
    }
}

#[test]
fn what_looks_for_no_code_in_the_folder_is_let_through() {
    let let_through = [
        "[credential]\n\thelper = store\n",
        "[credential]\n\thelper =\n\thelper = cache --timeout=300\n",
        "[credential \"https://example.com\"]\r\n\thelper =\r\tmanager-core\t \r\n",
        "[core]\n\tsshCommand = ssh\n",
        "[core]\n\tsshCommand = ssh -i ~/.ssh/id_work -F /dev/null\n",
        "[core]\r\n\tsshcommand = ssh -o IdentitiesOnly=yes \t-i C:/x/.ssh/id_work\r\n",
        "[merge \"ours\"]\n\tdriver = true\n",
    ];
    let other = [
        "[credential]\n\thelper = !./x\n",
        "[credential]\n\thelper = /usr/bin/x\n",
        "[credential]\n\thelper = ../x\n",
        "[credential]\n\thelper = store\x0c\n",
        "[credential]\n\thelper = \x0cstore\n",
        "[credential \"https://example.com\"]\n\thelper = store\\\n;x\n",
        "[core]\n\taskPass = x\n",
        "[core]\n\tsshCommand = ./ssh\n",
        "[core]\n\tsshCommand = x ssh\n",
        "[core]\n\tsshCommand = ssh -i\n",
        "[core]\n\tsshCommand = ssh -i $(x)\n",
        "[core]\n\tsshCommand = ssh -i x\\\n -F x\n",
        "[core]\n\tsshCommand = ssh -F .ssh/config\n",
        "[core]\n\tsshCommand = ssh -o ProxyCommand=x\n",
        "[core]\n\tsshCommand = ssh -v\n",
        "[core]\n\tsshCommand = ssh -i x && x\n",
        // To a shell this is one word, the name of a file.
        "[core]\n\tsshCommand = ssh\r-i\r./x\n",
        "[core]\n\tsshCommand\n",
        "[merge \"x\"]\n\tdriver = tool\n",
        "[merge \"x\"]\n\tdriver = ./true\n",
        "[merge \"x\"]\n\tdriver = true; x\n",
        "[merge \"x\"]\n\tdriver = true\\\n; x\n",
        // Each of the three only for its own setting.
        "[core]\n\taskPass = ssh\n",
        "[diff]\n\texternal = store\n",
        "[diff]\n\texternal = true\n",
    ];
    for form in FORMS {
        for (rows, more) in [(&let_through[..], ""), (&other[..], " programs")] {
            for text in rows {
                assert_eq!(with(form, "config", text), own(more), "{text:?} in {form:?}");
            }
        }
    }
}

#[test]
fn the_settings_and_the_hooks_of_submodules_count() {
    for form in FORMS {
        for dir in ["sub", "libs/sub", "sub/modules/deep", "HEAD"] {
            let git_dir = format!("~/job/.git/modules/{dir}");
            for (file, text, more) in [
                ("config", "[core]\n\tworktree = ../../../sub\n", ""),
                ("config", EXTERNAL, " programs"),
                ("config.worktree", EXTERNAL, " programs"),
                ("config", HOOKS_PATH, " hooks"),
                ("hooks/post-index-change", "x", " hooks"),
            ] {
                let mut computer = Computer::new(form);
                computer
                    .repository("~/job/.git/modules/other")
                    .repository("~/job/.git/modules/sub");
                computer.repository(&git_dir).write(&format!("{git_dir}/{file}"), text);
                let found = computer.found("~/job");
                assert_eq!(found, own(more), "{dir}/{file} with {text:?} in {form:?}");
            }
        }
        // Those of a worktree lie with the worktree.
        let mut computer = Computer::new(form);
        let git_dir = "~/main/.git/worktrees/w/modules/sub";
        computer.worktree("~/job/tree").repository(git_dir);
        computer.write(&format!("{git_dir}/config"), EXTERNAL);
        let expected = "~/main/.git/worktrees/w programs";
        assert_eq!(computer.found("~/job/tree"), expected, "a worktree in {form:?}");
    }
}

#[test]
fn what_nobody_can_rule_out_counts_as_there() {
    let all = own(" hooks programs");
    let sub = "~/job/.git/modules/sub";
    for form in FORMS {
        for path in ["hooks", "config", "modules", "modules/sub/HEAD", "modules/sub/config"] {
            let mut computer = Computer::new(form);
            computer.repository(sub).lock(&format!("~/job/.git/{path}"));
            assert_eq!(computer.found("~/job"), all, "{path} locked in {form:?}");
        }
        for path in ["hooks", "config", "modules", "modules/sub", "modules/sub/config"] {
            let mut computer = Computer::new(form);
            computer.repository(sub).repository("~/other/.git");
            computer.repository("~/other/.git/modules/sub");
            computer.link(&format!("~/job/.git/{path}"), &format!("~/other/.git/{path}"));
            // A hooks folder says nothing of the settings.
            let expected = if path == "hooks" { own(" hooks") } else { all.clone() };
            assert_eq!(computer.found("~/job"), expected, "{path} a link in {form:?}");
        }
        // One of which a part is missing is none to git, and nobody knows what is there.
        let mut computer = Computer::new(form);
        computer.add("~/job/.git/modules/sub/objects").write("~/job/.git/modules/sub/config", "");
        assert_eq!(computer.found("~/job"), all, "half a submodule in {form:?}");
    }
}

#[test]
fn what_is_read_of_a_repository_ends_at_a_bound() {
    let all = own(" hooks programs");
    for form in FORMS {
        for (length, expected) in [(MAX_CONFIG, own("")), (MAX_CONFIG + 1, all.clone())] {
            let found = with(form, "config", &" ".repeat(length));
            assert_eq!(found, expected, "{length} bytes in {form:?}");
        }
        // With the one that is there already.
        for (more, expected) in [(MAX_HOOKS - 2, own("")), (MAX_HOOKS - 1, all.clone())] {
            let mut computer = Computer::new(form);
            for n in 0..more {
                computer.write(&format!("~/job/.git/hooks/{n}.sample"), "x");
            }
            assert_eq!(computer.found("~/job"), expected, "{more} more samples in {form:?}");
        }
        // With the repository itself and the folder of its submodules.
        for (count, expected) in [(MAX_FOLDERS - 2, own("")), (MAX_FOLDERS - 1, all.clone())] {
            let mut computer = Computer::new(form);
            for n in 0..count {
                computer.repository(&format!("~/job/.git/modules/{n}"));
            }
            assert_eq!(computer.found("~/job"), expected, "{count} submodules in {form:?}");
        }
        // A line of this kind would take minutes if each place in it were read to its end.
        let half = MAX_CONFIG / 4;
        let places = format!("{}{}", "]=".repeat(half), " ".repeat(2 * half));
        assert_eq!(with(form, "config", &places), own(""), "many places in {form:?}");
    }
}

#[test]
fn a_repository_of_plain_files_is_not_the_job_s() {
    for form in FORMS {
        let mut computer = Computer::new(form);
        // A worker writes each of these as it writes any file of the job's folder.
        computer.write("~/job/x/HEAD", "ref: refs/heads/main\n").write("~/job/x/config", EXTERNAL);
        computer.add("~/job/x/objects/a").add("~/job/x/refs/a").add("~/job/x/sub");
        for folder in ["~/job/x", "~/job/x/sub"] {
            assert_eq!(computer.found(folder), NONE, "{folder} in {form:?}");
        }
        assert_eq!(computer.found("~/job"), own(""), "the job's own in {form:?}");
        // This one takes a yes by hand to write.
        computer.write("~/job/sub/.git", "gitdir: ../x\n");
        assert_eq!(computer.found("~/job/sub"), "~/job/x programs", "{form:?}");
    }
}
