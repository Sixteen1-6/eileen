#!/usr/bin/env python3
"""Build the data files of the Eileen progress dashboard.

Reads, without changing anything:
  - docs/BUILD.md at origin/main of a local clone of github.com/Sixteen1-6/eileen
    (the acceptance items of section 6 and the work package titles),
  - every pull request of the repository, through `gh api`,
  - status.json beside this script: the judged state of each acceptance item.

Writes seven JSON files, each {"rows": [...], "meta": [...]}, to the output folder:
  wps.json, items.json, s1.json, s1_linux.json, prs.json, weekly.json, summary.json.
In the clone it only runs `git fetch origin main`; it writes nothing else there.

Usage: python3 -I build_data.py --repo /home/claude/eileen --out /tmp/eileen-progress
"""

import argparse
import datetime as dt
import json
import os
import re
import subprocess
import sys

REPO = "Sixteen1-6/eileen"
HERE = os.path.dirname(os.path.abspath(__file__))

# Plan order (BUILD.md section 0 and 6.1, as amended on 2026-12-12), with a short name and stage.
PACKAGES = [
    ("WP12", "Mesh: agents on every computer", "First, from Dec 12"),
    ("WP0", "Foundation", "W0, then W1"),
    ("WP1", "Core logic and simulation", "W1"),
    ("WP3", "Claude harness and brain", "W1"),
    ("WP4", "Voice", "W1 slice, W2"),
    ("WP2", "Runtime and slice S1", "W1"),
    ("WP7", "Intent, settings, learning", "W3, W4"),
    ("WP5", "Desktop control", "W3"),
    ("WP6", "App adapters", "W4"),
    ("WP8", "HUD and first run", "W5"),
    ("WP9", "Test fleet and demo", "W6"),
    ("WP10", "Linux", "Alongside"),
    ("WP13", "macOS", "After Mesh"),
]

# Slice S1's path (BUILD.md sections 6.3 to 6.6 and the work package files): the branches whose
# merge it needs. The audio and speech series add their parts as they open (see main()).
S1_FIXED = [
    ("Core (WP1)", "wp1/minimal-core", "Minimal core"),
    ("Core (WP1)", "wp1/speech-life", "The core runs the speech process"),
    ("Runtime (WP2)", "amend/wp2-ipc-home", "Plan: pipes, callers and probes"),
    ("Runtime (WP2)", "amend/wp2-session-wiring", "Plan: session endpoints"),
    ("Runtime (WP2)", "wp2/supervisor-pipes", "Supervisor pipes"),
    ("Runtime (WP2)", "wp2/supervisor-callers", "Callers and the jobs registry"),
    ("Runtime (WP2)", "wp2/path-probe-trait", "PathProbe trait"),
    ("Runtime (WP2)", "wp2/shell-local-time", "Local time zone"),
    ("Runtime (WP2)", "wp2/speech-transport", "Speech transport"),
    ("Runtime (WP2)", "wp2/driver", "Driver loop, part 1"),
    ("Runtime (WP2)", "wp2/driver-loop", "Driver loop, part 2"),
    ("Runtime (WP2)", "wp2/hook-endpoint", "Hook endpoint"),
    ("Runtime (WP2)", "wp2/dispatcher", "Dispatcher pipe"),
    ("Runtime (WP2)", "wp2/path-classes", "Path classes"),
    ("Runtime (WP2)", "wp2/shell-tray", "Tray and mute hotkey"),
    ("Runtime (WP2)", "wp2/s1-live", "Slice S1 wired end to end"),
    ("Claude (WP3)", "wp3/worker-ready", "Worker readiness"),
    ("Claude (WP3)", "wp3/worker-brain", "One worker job and one brain turn"),
]

# The same steps on Linux (WP10), by the step's branch: SHARED when the branch is neutral code or a
# plan that Linux uses as it is, else every branch Linux needs for what the step gives Windows, in
# merge order. Wiring into `eileen run` is asked of Linux where main has it for Windows. A name no
# pull request has is a planned one. The note says why, for the page; on a step with branches of its
# own it tells what is missing, so the page shows it only until they have all merged.
SHARED = ()
S1_LINUX = {
    "wp1/minimal-core": (SHARED, "The core is neutral code."),
    "wp1/speech-life": (SHARED, "The core's rules for the speech process are neutral code."),
    "amend/wp2-ipc-home": (SHARED, "A plan, which Linux's sockets, caller checks and path probe follow."),
    "amend/wp2-session-wiring": (SHARED, "A plan, the same on every OS."),
    "wp2/supervisor-pipes": (
        ("wp2/supervisor-pipes", "wp10/ipc-linux-pipes"),
        "On Linux the pipes are Unix sockets that only the user can open."),
    "wp2/supervisor-callers": (
        ("wp2/supervisor-callers", "wp10/ipc-linux-callers", "wp10/supervisor-tree-kill",
         "wp10/jobs-by-parents-walk", "wp10/run-adopts-orphans"),
        "Linux checks its callers and has the registry, the commands a worker runs belong to its "
        "job, and a cancel ends what runs below the session. One whose parent has exited still "
        "outlives the cancel; a Windows job holds it."),
    "wp2/path-probe-trait": (SHARED, "The trait and its fake are neutral. The run's use of a probe "
                                     "counts under path classes."),
    "wp2/shell-local-time": (
        ("wp10/linux-local-time", "wp10/cli-wire-shell-linux"),
        "eileen run has Linux's own zone reader, so Eileen tells the local time there."),
    "wp2/speech-transport": (SHARED, "Neutral code, over Linux's own sockets and caller checks."),
    "wp2/driver": (SHARED, "The driver loop is neutral code."),
    "wp2/driver-loop": (SHARED, "The event bus and the console view are neutral code."),
    "wp2/hook-endpoint": (SHARED, "Neutral code, over Linux's own caller checks."),
    "wp2/dispatcher": (SHARED, "Neutral code, so it moves with Windows' step."),
    "wp2/path-classes": (
        ("wp2/path-classes", "wp10/path-probe-linux", "wp10/path-rules-linux",
         "wp10/path-classes-linux", "wp10/path-places-linux", "wp10/cli-wire-shell-linux"),
        "The run's servers class a worker's paths in Linux's own form (wp10/path-classes-linux), with "
        "its lists of credential, browser and toolchain folders (wp10/path-places-linux) and Linux's "
        "probe. No job by the real claude has run there yet."),
    "wp2/shell-tray": (
        ("wp10/shell-tray", "wp10/shell-shortcuts-holder", "wp10/shell-mute-inputs",
         "wp10/shell-component-mute", "wp10/cli-wire-shell-linux", "wp10/portal-press-unmutes"),
        "eileen run starts the tray and the hotkey on both systems. On Ubuntu 26.04 the hotkey mutes "
        "and unmutes and the tray only mutes, tested against stand-ins and not yet seen on a real "
        "desktop. 24.04 has no portal for the hotkey, so there only a restart unmutes."),
    "wp2/s1-live": (
        ("wp2/s1-live", "wp10/cli-wire-shell-linux", "wp10/run-speakers-linux",
         "wp10/run-microphone-linux"),
        "On Linux this also needs every Linux branch of the steps it is built from. A Windows run has "
        "its microphone and speakers since #889. A Linux run gets its speakers from "
        "wp10/run-speakers-linux and its microphone from wp10/run-microphone-linux."),
    "wp3/worker-ready": (SHARED, "The worker's ready and refused states are neutral code."),
    "wp3/worker-brain": (
        ("wp3/worker-brain", "wp10/brain-env-unix"),
        "A Linux brain's environment has its Unix list, with HOME, under which claude keeps its "
        "sign-in. The step itself is left, on both systems."),
    "wp4/s1-audio-transport": (SHARED, "Neutral traits and a transport for tests."),
    "wp4/s1-audio-ring": (SHARED, "The speech ring is neutral code."),
    "wp4/s1-audio-resample": (SHARED, "The resamplers are neutral code."),
    "wp4/s1-audio-sources": (SHARED, "The file sources and sinks are neutral code."),
    "wp4/s1-audio-playback": (SHARED, "Playback is neutral code."),
    "wp4/s1-audio-aec": (SHARED, "Echo cancellation is neutral code."),
    "wp4/s1-audio-link": (SHARED, "The audio side of the speech pipe is neutral code."),
    "wp4/s1-audio-commands": (SHARED, "Serving the speech commands is neutral code."),
    "wp4/s1-audio-barge-windows": (SHARED, "The barge-in count is neutral code."),
    "wp4/s1-audio-devices": (
        ("wp4/s1-audio-devices", "wp10/audioserver-crate-row", "wp10/audioserver-client",
         "wp10/audioserver-defaults", "wp10/audioserver-record", "wp10/audioserver-playback",
         "wp10/audio-endpoints-defaults", "wp10/audio-linux-streams", "wp10/audio-linux-host",
         "wp10/run-microphone-linux"),
        "The device thread is neutral, and Linux's microphone, loopback and speakers open through "
        "Eileen's own audio-server client. A Linux run has its speakers, and its microphone comes "
        "with wp10/run-microphone-linux."),
    "wp4/s1-audio": (("wp4/s1-audio",), "Complete on Linux only with its real devices too."),
    "wp4/s1-speech-turn": (SHARED, "The turn rules are neutral code."),
    "wp4/s1-speech-vad": (
        ("wp4/s1-speech-vad", "wp10/onnxruntime-linux-row", "wp10/speech-engines-linux"),
        "On Linux x64 the engine builds and opens its own pinned ONNX Runtime. No run loads the model "
        "on any system yet."),
    "wp4/s1-speech-smart-turn": (
        ("wp4/s1-speech-smart-turn", "wp10/onnxruntime-linux-row", "wp10/speech-engines-linux"),
        "As for the Silero engine: it builds on Linux x64, and no run loads the model yet."),
    "wp4/s1-speech-setup": (
        ("wp4/s1-speech-setup", "wp10/speech-setup-data-dir"),
        "Setup finds Eileen's data folder on Linux as eileen run does, with nothing to set."),
    "wp4/s1-speech-nemo-mel": (SHARED, "The recognizer's sound features are neutral code."),
    "wp4/s1-speech-transducer": (SHARED, "The recognizer's search is neutral code."),
    "wp4/s1-speech-seams": (SHARED, "How engines plug into the speech process is neutral code."),
    "wp4/s1-speech-phonon": (
        SHARED,
        "Phonon runs in pure Rust, the same code on every OS. No run starts it on any system yet, and "
        "nobody has recorded it speaking with its model on Linux."),
    "wp4/s1-speech-native": (
        ("wp10/onnxruntime-linux-row", "wp10/speech-engines-linux", "wp4/s1-speech-native"),
        "Linux x64 opens its pinned ONNX Runtime by path already. This step's own branch, which makes "
        "that one loader for every system, is left."),
    "wp4/s1-speech-asr-thread": (SHARED, "The recognizer's thread is neutral code."),
    "wp4/s1-speech-outbox": (SHARED, "The order of the listening events is neutral code."),
    "wp4/s1-speech-speaking": (SHARED, "The rules of Eileen's speech and the voice's thread are "
                                       "neutral code."),
    "wp4/s1-speech-nemotron": (
        ("wp10/onnxruntime-linux-row", "wp10/speech-engines-linux", "wp4/s1-speech-nemotron"),
        "The recognizer's model runs through ONNX Runtime, which Linux x64 has. This step's own "
        "branch is left."),
    "wp4/s1-speech": (("wp4/s1-speech",), "Complete on Linux only with its engines and setup too."),
}
# The steps that close others. On Windows their merge means those before them have merged; Linux's
# branches merge on their own, so on Linux each also needs what the steps named here need.
S1_LINUX_AFTER = {
    "wp4/s1-audio": ("wp4/s1-audio-devices",),
    "wp4/s1-speech": ("wp4/s1-speech-vad", "wp4/s1-speech-smart-turn", "wp4/s1-speech-setup",
                      "wp4/s1-speech-native", "wp4/s1-speech-nemotron"),
    "wp2/s1-live": ("wp2/supervisor-pipes", "wp2/supervisor-callers", "wp2/shell-local-time",
                    "wp2/path-classes", "wp2/shell-tray", "wp3/worker-brain", "wp4/s1-audio",
                    "wp4/s1-speech"),
}
# From the least advanced to the most.
STATES = ["not opened", "draft", "open", "merged"]


def sh(args, cwd=None):
    done = subprocess.run(args, cwd=cwd, capture_output=True, text=True)
    if done.returncode != 0:
        sys.exit(f"{' '.join(args[:3])} failed ({done.returncode}): {done.stderr.strip()}")
    return done.stdout


def gh_pulls():
    prs, page = [], 1
    while True:
        out = sh(["gh", "api", f"repos/{REPO}/pulls?state=all&per_page=100&page={page}"])
        batch = json.loads(out)
        if not batch:
            break
        prs.extend(batch)
        page += 1
        if page > 30:
            break
    return prs


def package_of(pr):
    ref = (pr["head"]["ref"] or "").lower()
    title = pr["title"] or ""
    m = re.match(r"\s*WP(\d+):", title)
    if m:
        return f"WP{m.group(1)}"
    m = re.search(r"(?:^|[/-])wp(\d+)(?:[/-]|$)", ref)
    if m:
        return f"WP{m.group(1)}"
    if ref.startswith("ubuntu-compatible"):
        return "WP10"
    if ref.startswith("dependabot/") or ref.startswith("deps/"):
        return "Dependencies"
    if ref.startswith("amend/"):
        return "Plan"
    return "Other"


def acceptance(build_md):
    items, titles, wp, inacc = [], {}, None, False
    for line in build_md.split("\n"):
        if line.startswith("## 7."):
            break
        m = re.match(r"^### 6\.\d+ (WP\d+): (.*)", line)
        if m:
            wp, inacc = m.group(1), False
            titles[wp] = m.group(2)
            continue
        if line.startswith("- **Acceptance.**"):
            inacc = True
            continue
        if inacc and line.startswith("- **"):
            inacc = False
        if inacc:
            m = re.match(r"^  (\d+)\. (.*)", line)
            if m:
                items.append({"wp": wp, "n": int(m.group(1)), "text": m.group(2)})
    return items, titles


def plain(text):
    text = re.sub(r"\[([^\]]+)\]\([^)]+\)", r"\1", text)
    return text.replace("`", "").replace("**", "")


def label(text):
    t = plain(text)
    prefix = ""
    m = re.match(r"^((?:Phase [AB]|[A-Z]\d|M\d)(?:, [^:]{0,40})?): ", t)
    if m:
        prefix, t = m.group(1) + ": ", t[m.end():]
    cut = len(t)
    for sep in ["; ", ". ", " (", ": "]:
        i = t.find(sep, 25)
        if 0 < i < cut:
            cut = i
    t = t[:cut]
    if t.count("(") > t.count(")"):
        t = t[:t.rfind("(")].rstrip(" ,")
    room = 110 - len(prefix)
    if len(t) > room:
        t = t[:room - 3].rsplit(" ", 1)[0].rstrip(" ,") + "..."
    return prefix + t


def linux_needs(branch):
    """The branches Linux needs for the step `branch`, each once, in merge order."""
    needs = list(S1_LINUX[branch][0] or (branch,))
    for before in S1_LINUX_AFTER.get(branch, ()):
        needs += linux_needs(before)
    return list(dict.fromkeys(needs))


def iso(ts):
    return dt.datetime.fromisoformat(ts.replace("Z", "+00:00"))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--repo", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--status", default=os.path.join(HERE, "status.json"))
    a = ap.parse_args()

    sh(["git", "fetch", "-q", "origin", "main"], cwd=a.repo)
    head = sh(["git", "rev-parse", "--short", "origin/main"], cwd=a.repo).strip()
    head_date = sh(["git", "log", "-1", "--format=%cI", "origin/main"], cwd=a.repo).strip()
    build_md = sh(["git", "show", "origin/main:docs/BUILD.md"], cwd=a.repo)
    status = json.load(open(a.status))
    judged = status.get("items", {})
    labels = status.get("labels", {})

    items, titles = acceptance(build_md)
    if not items:
        sys.exit("found no acceptance items in docs/BUILD.md section 6; nothing written")
    keys = {f"{i['wp']}.{i['n']}" for i in items}
    unknown = sorted(set(judged) - keys)
    if unknown:
        print("status.json names items BUILD.md no longer has:", ", ".join(unknown), file=sys.stderr)

    now = dt.datetime.now(dt.timezone.utc).replace(microsecond=0)
    prs = gh_pulls()
    merged = [p for p in prs if p.get("merged_at")]
    opened = [p for p in prs if p["state"] == "open"]

    # Acceptance items.
    item_rows = []
    for i in items:
        k = f"{i['wp']}.{i['n']}"
        j = judged.get(k, {})
        item_rows.append({
            "key": k, "wp": i["wp"], "n": i["n"],
            "status": j.get("s", "open"),
            "label": labels.get(k) or label(i["text"]),
            "note": j.get("note", ""), "evidence": j.get("ev", ""),
            "text": plain(i["text"]),
        })

    # Work packages.
    wp_rows = []
    for order, (wp, name, stage) in enumerate(PACKAGES, 1):
        mine = [r for r in item_rows if r["wp"] == wp]
        done = sum(r["status"] == "done" for r in mine)
        part = sum(r["status"] == "partial" for r in mine)
        total = len(mine)
        score = done + 0.5 * part
        pm = [p for p in merged if package_of(p) == wp]
        po = [p for p in opened if package_of(p) == wp]
        last = max((p["merged_at"] for p in pm), default="")
        if total and score == total:
            state = "Done"
        elif score > 0 or pm or po:
            state = "In progress"
        else:
            state = "Not started"
        wp_rows.append({
            "order": order, "wp": wp, "name": name, "stage": stage,
            "title": titles.get(wp, name), "items": total, "done": done, "partial": part,
            "open": total - done - part, "score": score,
            "pct": round(100 * score / total, 1) if total else 0.0,
            "merged_prs": len(pm), "open_prs": len(po),
            "last_merged": last[:10], "state": state,
        })

    # Slice S1 steps.
    by_ref = {}
    for p in prs:
        by_ref.setdefault(p["head"]["ref"], []).append(p)

    def step(group, branch, name):
        ps = by_ref.get(branch, [])
        m = [p for p in ps if p.get("merged_at")]
        o = [p for p in ps if p["state"] == "open"]
        if m:
            p = max(m, key=lambda p: p["merged_at"])
            st, date = "merged", p["merged_at"]
        elif o:
            p = o[0]
            st, date = ("draft" if p.get("draft") else "open"), p["created_at"]
        else:
            p, st, date = None, "not opened", ""
        return {"group": group, "branch": branch, "step": name, "state": st,
                "pr": p["number"] if p else None, "date": date[:10],
                "url": p["html_url"] if p else ""}

    s1 = [step(*s) for s in S1_FIXED]
    for series, final, final_name in [("Audio (WP4)", "wp4/s1-audio", "Audio series complete"),
                                      ("Speech (WP4)", "wp4/s1-speech", "Speech series complete")]:
        parts = {}
        for p in prs:
            ref = p["head"]["ref"]
            if ref.startswith(final + "-") and (p.get("merged_at") or p["state"] == "open"):
                parts[ref] = min(parts.get(ref, 10**9), p["number"])
        for ref in sorted(parts, key=parts.get):
            title = re.sub(r"^\s*WP\d+:\s*", "", by_ref[ref][0]["title"])
            s1.append(step(series, ref, title))
        s1.append(step(series, final, final_name))
    # The gate is WP2 acceptance 1: the slice passing live on the owner's PC, not a merge.
    gate = next((r for r in item_rows if r["key"] == "WP2.1"), None)
    s1.append({"group": "The gate", "branch": "WP2 acceptance 1", "step": "Slice S1 passes live on the owner's PC",
               "state": "passed" if gate and gate["status"] == "done" else "not yet",
               "pr": None, "date": "", "url": ""})
    for n, r in enumerate(s1, 1):
        r["order"] = n

    # The same steps on Linux: merged only when every branch the step needs there has merged.
    steps = [r["branch"] for r in s1[:-1]]
    unjudged = [b for b in steps if b not in S1_LINUX]
    if unjudged:
        print("S1_LINUX does not judge these steps, so they do not count on Linux:",
              ", ".join(unjudged), file=sys.stderr)
    gone = [b for b in S1_LINUX if b not in steps]
    if gone:
        print("S1_LINUX names steps slice S1 no longer has:", ", ".join(gone), file=sys.stderr)

    def linux_step(r):
        row = {"group": r["group"], "branch": r["branch"], "step": r["step"], "state": "not judged",
               "pr": None, "date": "", "url": "", "order": r["order"], "needs": [],
               "note": "Nobody has judged yet what Linux needs for this step."}
        if r["branch"] in unjudged:
            return row
        needs = [step("", b, "") for b in linux_needs(r["branch"])]
        # The branch that holds the step back or, once all have merged, the last to merge.
        held = min(needs, key=lambda p: STATES.index(p["state"]))
        if held["state"] == "merged":
            held = max(needs, key=lambda p: (p["date"], p["pr"]))
        row.update({k: held[k] for k in ("state", "pr", "date", "url")})
        row["needs"] = [{k: p[k] for k in ("branch", "state", "pr")} for p in needs]
        own, row["note"] = S1_LINUX[r["branch"]]
        if own and row["state"] == "merged":
            row["note"] = "Every branch Linux needs for this step has merged."
        # A step that closes others does not count over a part of theirs nobody has judged.
        parts = [b for b in unjudged if r["branch"] == "wp2/s1-live" or b.startswith(r["branch"] + "-")]
        if row["state"] == "merged" and parts:
            row.update(state="not judged", note="Waits for a judgment of: " + ", ".join(parts) + ".")
        return row

    s1_linux = [linux_step(r) for r in s1[:-1]]
    # Linux's gate is WP10 acceptance 3: the slice passing live on Ubuntu 26.04.
    gate = next((r for r in item_rows if r["key"] == "WP10.3"), None)
    s1_linux.append({"group": "The gate", "branch": "WP10 acceptance 3",
                     "step": "Slice S1 passes live on Ubuntu 26.04",
                     "state": "passed" if gate and gate["status"] == "done" else "not yet",
                     "pr": None, "date": "", "url": "", "order": len(s1), "needs": [],
                     "note": gate["note"] if gate else ""})
    s1m, s1lm = (sum(r["state"] in ("merged", "passed") for r in rows) for rows in (s1, s1_linux))

    # Pull requests: every open one, and those merged in the last 30 days (at most 60).
    def pr_row(p):
        st = "merged" if p.get("merged_at") else ("draft" if p.get("draft") else "open")
        return {"number": p["number"], "title": p["title"], "package": package_of(p),
                "state": st, "date": (p.get("merged_at") or p["created_at"])[:10],
                "author": p["user"]["login"], "branch": p["head"]["ref"], "url": p["html_url"]}

    recent = sorted([p for p in merged if iso(p["merged_at"]) >= now - dt.timedelta(days=30)],
                    key=lambda p: p["merged_at"], reverse=True)[:60]
    pr_rows = [pr_row(p) for p in sorted(opened, key=lambda p: p["number"], reverse=True)]
    pr_rows += [pr_row(p) for p in recent]

    # Merged pull requests per week (weeks start Monday, UTC), the last 12 weeks.
    monday = (now - dt.timedelta(days=now.weekday())).date()
    weeks = [monday - dt.timedelta(weeks=w) for w in range(11, -1, -1)]
    weekly = []
    for w in weeks:
        end = w + dt.timedelta(days=7)
        c = sum(w <= iso(p["merged_at"]).date() < end for p in merged)
        weekly.append({"week": w.isoformat(), "merged": c})

    summary = [{
        "generated_at": now.isoformat().replace("+00:00", "Z"),
        "head_sha": head, "head_date": head_date,
        "assessed_at": status.get("assessed_at", ""), "assessed_sha": status.get("assessed_sha", ""),
        "merged_total": len(merged), "open_total": len(opened),
        "merged_7d": sum(iso(p["merged_at"]) >= now - dt.timedelta(days=7) for p in merged),
        "how": status.get("how", ""),
        "s1_merged": s1m, "s1_total": len(s1),
        "s1_linux_merged": s1lm, "s1_linux_total": len(s1_linux),
    }]

    code = open(os.path.abspath(__file__)).read()
    meta = [
        {"label": "build_data.py", "value": code, "type": "code", "lang": "python"},
        {"label": "Input", "value": f"github.com/{REPO}: docs/BUILD.md at {head} and its pull requests; "
                                    f"status.json assessed at {status.get('assessed_sha', '?')} "
                                    f"on {status.get('assessed_at', '?')}"},
    ]
    os.makedirs(a.out, exist_ok=True)
    for name, rows in [("wps", wp_rows), ("items", item_rows), ("s1", s1),
                       ("s1_linux", s1_linux), ("prs", pr_rows), ("weekly", weekly),
                       ("summary", summary)]:
        with open(os.path.join(a.out, f"{name}.json"), "w") as f:
            json.dump({"rows": rows, "meta": meta}, f, ensure_ascii=False, indent=1)
    tot = sum(r["items"] for r in wp_rows)
    sc = sum(r["score"] for r in wp_rows)
    print(f"main {head}; {len(merged)} merged, {len(opened)} open; acceptance {sc}/{tot} "
          f"({100 * sc / tot:.1f}%); slice S1 {s1m}/{len(s1)} steps merged, "
          f"on Linux {s1lm}/{len(s1_linux)}")


if __name__ == "__main__":
    main()
