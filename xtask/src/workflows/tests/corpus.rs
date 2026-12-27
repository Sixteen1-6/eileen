//! The corpus that `fuzz.yml` grows from night to night, in an artifact of `main`'s runs. A mistake
//! in it would only show in what the nights no longer find, so the scripts that find, take up and
//! replace it are run here with a stand-in for `gh`.

use serde_json::{Value, json};

use super::{BashStep, bash_step_in, bash_step_of, job, jobs, position, steps, try_position};
use crate::repo::mem::ScratchGit;

const ACTION: &str = include_str!("../../../../.github/actions/fuzz-corpus/action.yml");
const FUZZ: &str = include_str!("../../../../.github/workflows/fuzz.yml");

/// GitHub as the scripts see it: the artifacts of `page0` and `page1`, the workflow of run 7 in
/// `workflow7` and so on, and what each run has kept in `run7`.
const GH: &str = "gh() {
  case \"$*\" in
    'api --paginate repos/o/r/actions/artifacts?name=fuzz-corpus&per_page=100 --jq '*)
      jq --raw-output \"$5\" page0 page1 ;;
    'api repos/o/r/actions/runs/'*' --jq .path') cat \"workflow${2##*/}\" ;;
    'run download '*' --name fuzz-corpus --dir '*) mkdir -p \"$7\" && cp -R \"run$3/.\" \"$7\" ;;
    'run download '*' --pattern fuzz-corpus-* --dir '*) cp -R \"handed$3\" \"$7\" ;;
    *) echo \"no stand-in for gh $*\"; return 2 ;;
  esac
}";

const NIGHTLY: &str = ".github/workflows/nightly.yml";

/// An artifact as GitHub lists it: when it was made, by which run, and what that ran for. That of
/// run 7 has the id 70.
fn artifact(created_at: &str, run: u32, branch: &str, repository: u32, expired: bool) -> Value {
    json!({
        "id": run * 10,
        "created_at": created_at,
        "expired": expired,
        "workflow_run": {
            "id": run, "head_branch": branch, "head_repository_id": repository, "repository_id": 1
        }
    })
}

/// Runs a script in a scratch directory. Returns its exit code and what it said, errors last.
fn run(scratch: &ScratchGit, mut step: BashStep) -> (Option<i32>, String) {
    let output = step
        .current_dir(scratch.path())
        .env("GH_REPO", "o/r")
        .env("RUNNER_TEMP", "temp")
        .output()
        .unwrap();
    (output.status.code(), String::from_utf8([output.stdout, output.stderr].concat()).unwrap())
}

/// What the action finds where GitHub lists these artifacts, two pages of them, and each run in
/// `workflows` is of that workflow.
fn found(pages: [&[Value]; 2], workflows: &[(u32, &str)], gh: &str) -> (Option<i32>, String) {
    let scratch = ScratchGit::new("corpus-found");
    for (at, artifacts) in pages.iter().enumerate() {
        scratch.write(&format!("page{at}"), &json!({ "artifacts": artifacts }).to_string());
    }
    for (run, workflow) in workflows {
        scratch.write(&format!("workflow{run}"), workflow);
    }
    let steps = steps(&ACTION.lines().collect::<Vec<_>>());
    let (code, _) = run(&scratch, bash_step_in(&steps, "Find the newest corpus of main", gh));
    (code, std::fs::read_to_string(scratch.path().join("outputs")).unwrap_or_default())
}

/// The files below a folder of the scratch directory, in order.
fn files(scratch: &ScratchGit, folder: &str) -> Vec<String> {
    let mut files = Vec::new();
    let mut folders = vec![scratch.path().join(folder)];
    while let Some(next) = folders.pop() {
        for entry in std::fs::read_dir(next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let below = path.strip_prefix(scratch.path().join(folder)).unwrap();
                files.push(below.to_str().unwrap().to_owned());
            }
        }
    }
    files.sort();
    files
}

#[test]
fn the_newest_corpus_that_a_night_on_main_has_kept_is_found() {
    let nights = [
        artifact("2026-12-24T23:00:00Z", 9, "main", 1, false),
        artifact("2026-12-25T23:00:00Z", 7, "main", 1, false),
    ];
    let others = [
        artifact("2026-12-26T01:00:00Z", 11, "main", 1, true),
        artifact("2026-12-26T02:00:00Z", 12, "a-branch", 1, false),
        artifact("2026-12-26T03:00:00Z", 13, "main", 2, false),
        artifact("2026-12-26T04:00:00Z", 14, "main", 1, false),
    ];
    let workflows = [
        (7, NIGHTLY),
        (9, NIGHTLY),
        (11, NIGHTLY),
        (12, NIGHTLY),
        (13, NIGHTLY),
        (14, ".github/workflows/long.yml"),
    ];
    // Neither page has to hold the newest, nor the newest the highest number.
    for pages in [[&nights[..], &others[..]], [&others, &nights]] {
        assert_eq!(found(pages, &workflows, GH), (Some(0), "corpus=7/70\n".to_owned()));
    }
    assert_eq!(found([&others, &[]], &workflows, GH), (Some(0), String::new()), "none yet");
    // To go on without it would cost what the nights before have found.
    let no_list = GH.replace("jq --raw-output", "false && jq");
    let no_run = GH.replace("cat \"workflow", "false && cat \"workflow");
    for gh in [no_list, no_run] {
        assert_eq!(found([&nights, &[]], &workflows, &gh), (Some(1), String::new()));
    }
}

/// Who adds to the corpus: a run of `main` on itself. A run on somebody's commit starts from it
/// and leaves it as it was, whatever that commit keeps and calls it.
#[test]
fn only_the_nights_on_main_add_to_the_corpus() {
    let lines = |name| -> Vec<&str> { job(FUZZ, name).iter().map(|line| line.trim()).collect() };
    let corpus = lines("corpus");
    assert!(corpus.contains(&"needs: [plan, fuzz]"), "{corpus:#?}");
    let condition = "inputs.keep && !cancelled() && github.ref == 'refs/heads/main' && \
                     inputs.ref == '' && needs.fuzz.result != 'skipped'";
    let at = corpus.iter().position(|line| *line == "if: >-").unwrap();
    assert_eq!(corpus[at + 1..at + 3].join(" "), condition);

    let kept = [artifact("2026-12-25T23:00:00Z", 7, "main", 1, false)];
    let mut keepers = Vec::new();
    for entry in std::fs::read_dir(crate::repo_root().join(".github/workflows")).unwrap() {
        let file = entry.unwrap().file_name().into_string().unwrap();
        let path = format!(".github/workflows/{file}");
        let workflow = std::fs::read_to_string(crate::repo_root().join(&path)).unwrap();
        let keeps = |name: &&str| {
            let job = job(&workflow, name).join("\n");
            job.contains("/fuzz.yml") && job.contains("keep:")
        };
        let keeps = jobs(&workflow).iter().any(keeps);
        let (code, corpus) = found([&kept, &[]], &[(7, &path)], GH);
        assert_eq!((code, corpus.is_empty()), (Some(0), !keeps), "{file}");
        if keeps {
            keepers.push(file);
        }
    }
    assert_eq!(keepers, ["nightly.yml"]);
}

#[test]
fn a_runner_starts_from_what_its_targets_have_there() {
    let scratch = ScratchGit::new("corpus-start");
    for input in ["hud_line/a", "hud_line/b", "uia_text/not-asked-for"] {
        scratch.write(&format!("run7/{input}"), "");
    }
    let start = |gh: &str| {
        let mut step = bash_step_of(FUZZ, "fuzz", "Start from what main has found", gh);
        step.env("CORPUS", "7/70").env("TARGETS", "hud_line sim");
        step
    };
    let (code, said) = run(&scratch, start(&GH.replace("mkdir -p", "false && mkdir -p")));
    assert_eq!(code, Some(1), "not from nothing: {said}");
    let (code, said) = run(&scratch, start(GH));
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("2 inputs\nsim: none yet\n"), "{said}");
    assert_eq!(files(&scratch, "fuzz/target/fuzz-corpus"), ["hud_line/a", "hud_line/b"]);
}

/// The corpus that an attempt of run 20 keeps when `now` is the newest and the runners began with
/// `began_with`. They have fuzzed `hud_line`, where they pruned one input and found another, and
/// `sim`, which had none.
fn kept(began_with: &str, now: &str, attempt: &str) -> Vec<String> {
    let scratch = ScratchGit::new("corpus-kept");
    let newest = now.split('/').next().unwrap();
    for file in ["hud_line/pruned", "hud_line/old", "uia_text/not-fuzzed"] {
        scratch.write(&format!("run{newest}/{file}"), "");
    }
    for file in ["fuzz-corpus-1/hud_line/old", "fuzz-corpus-1/hud_line/new", "fuzz-corpus-2/sim/a"]
    {
        scratch.write(&format!("handed20/{file}"), "");
    }
    let mut step = bash_step_of(FUZZ, "corpus", "Put what this run has found in its place", GH);
    step.env("BEGAN_WITH", began_with).env("NOW", now);
    step.env("GITHUB_RUN_ID", "20").env("GITHUB_RUN_ATTEMPT", attempt);
    assert_eq!(run(&scratch, step), (Some(0), String::new()));
    files(&scratch, "corpus")
}

#[test]
fn what_a_target_has_now_takes_the_place_of_what_it_had() {
    let replaced = ["hud_line/new", "hud_line/old", "sim/a", "uia_text/not-fuzzed"];
    assert_eq!(kept("7/70", "7/70", "1"), replaced);
    assert_eq!(kept("", "", "1"), ["hud_line/new", "hud_line/old", "sim/a"], "the first night");
}

/// The next prune drops what adds nothing.
#[test]
fn a_run_takes_nothing_away_that_it_may_not_have_begun_with() {
    let both = ["hud_line/new", "hud_line/old", "hud_line/pruned", "sim/a", "uia_text/not-fuzzed"];
    for (began_with, now, attempt) in [
        ("7/70", "19/190", "1"), // another has kept one since
        ("", "19/190", "1"),
        ("7/70", "7/71", "1"), // or the same, started again
        ("7/70", "7/70", "2"), // this one is started again, and `7/70` may be its own by now
        ("20/200", "20/200", "3"),
    ] {
        assert_eq!(kept(began_with, now, attempt), both, "{began_with}, {now}, {attempt}");
    }
}

#[test]
fn each_job_takes_up_what_the_one_before_leaves() {
    let action = steps(&ACTION.lines().collect::<Vec<_>>());
    position(&action, &["name: Find the newest corpus of main\nid: find\n"]);
    let value = "\n  corpus:\n    description: Their ids as `<run>/<artifact>`, or nothing before the \
                 first one\n    value: ${{ steps.find.outputs.corpus }}\n";
    assert!(ACTION.contains(value), "{ACTION}");

    let plan = steps(&job(FUZZ, "plan"));
    let found = ["id: corpus\n", "uses: $/.github/actions/fuzz-corpus\n"];
    assert_eq!(position(&plan, &found), 0, "before any code of the commit runs: {plan:#?}");

    let fuzz = steps(&job(FUZZ, "fuzz"));
    let began = position(
        &fuzz,
        &[
            "name: Start from what main has found\nif: needs.plan.outputs.corpus != ''\n",
            "\nCORPUS: ${{ needs.plan.outputs.corpus }}\nTARGETS: ${{ matrix.targets }}\n",
        ],
    );
    let fuzzed = position(&fuzz, &["id: fuzz\n"]);
    // Also when a target has failed, which says nothing about what the others have found.
    let condition = "\nif: inputs.keep && !cancelled() && steps.fuzz.outcome != 'skipped'\n";
    let prune = "\ncargo --locked xtask fuzz --prune \"${targets[@]}\"\n";
    let pruned = position(&fuzz, &[condition, "\ntimeout-minutes: 15 #", prune]);
    position(&plan, &["id: plan\n", "\nPRUNE_MINUTES: ${{ inputs.keep && 15 || 0 }}\n"]);
    let handed = position(
        &fuzz,
        &[
            condition,
            "\nname: fuzz-corpus-${{ matrix.part }}\npath: fuzz/target/fuzz-corpus/\n",
            "\nretention-days: 7 #",
            "\noverwrite: true",
        ],
    );
    assert!(began < fuzzed && fuzzed < pruned && pruned < handed, "{fuzz:#?}");

    let corpus = steps(&job(FUZZ, "corpus"));
    let now = position(&corpus, &["id: now\nuses: $/.github/actions/fuzz-corpus\n"]);
    let began_with = "\nBEGAN_WITH: ${{ needs.plan.outputs.corpus }}\n";
    let put = position(&corpus, &[began_with, "\nNOW: ${{ steps.now.outputs.corpus }}\n"]);
    let kept = position(&corpus, &["\nname: fuzz-corpus\npath: corpus/\n", "\noverwrite: true"]);
    assert!(now < put && put < kept, "{corpus:#?}");
    assert!(try_position(&corpus, &["actions/checkout@"]).is_none(), "it runs none of the code");
}
