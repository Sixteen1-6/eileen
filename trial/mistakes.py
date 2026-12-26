# Plants one mistake at a time in the Mac crate, and prints which tests on real windows notice. It never merges.
import pathlib, re, subprocess, sys, time
source = pathlib.Path("crates/eileen-desktop-mac/src")
blocks = pathlib.Path("trial/mistakes.txt").read_text().strip("\n").split("\n--\n")
half = int(sys.argv[1])
blocks = blocks[half::2]
def run():
    start = time.time()
    told = subprocess.run(["cargo", "nextest", "run", "-p", "eileen-desktop-mac", "--locked", "--no-fail-fast", "-E", "test(/changing::(a|t|n)/) - test(/how_long/) + test(/::an_app_/)"], capture_output=True, text=True)
    text = told.stdout + told.stderr
    failed = sorted(set(re.findall(r"(?:FAIL|TIMEOUT|SIGABRT).*?::(?:changing|desktop)::(\S+)", text)))
    if "Summary" not in text:
        failed = ["does not build: " + " / ".join(re.findall(r"^error.*$", text, re.M))[:300]]
    return failed, time.time() - start
print("without a mistake:", *run(), flush=True)
for block in blocks:
    file, old, new = (block + "\n" if block.endswith("==") else block).split("\n==\n")
    path = source / file
    text = path.read_text()
    if text.count(old) != 1:
        print("not found once:", file, old[:60], flush=True)
        continue
    path.write_text(text.replace(old, new))
    failed, took = run()
    path.write_text(text)
    print("caught " if failed else "MISSED ", file, " ".join(old.split())[:90], "=>", " ".join(new.split())[:70], "|", failed, f"{took:.0f}s", flush=True)
