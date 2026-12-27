# Plants one mistake at a time in the Mac crate, and prints which tests on real windows notice. Each block of
# mistakes.txt has a file, the text to replace, the new text, the tests to run and the versions of macOS on
# which it counts. It never merges.
import pathlib, platform, re, subprocess, sys, time
source = pathlib.Path("crates/eileen-desktop-mac/src")
blocks = [b.split("\n==\n") for b in pathlib.Path("trial/mistakes.txt").read_text().strip("\n").split("\n--\n")]
version = platform.mac_ver()[0].split(".")[0]
part, parts = map(int, sys.argv[1].split("of"))
blocks = blocks[part::parts]
def run(names):
    start = time.time()
    told = subprocess.run(["cargo", "nextest", "run", "-p", "eileen-desktop-mac", "--locked", "--no-fail-fast", *names.split()], capture_output=True, text=True)
    text = told.stdout + told.stderr
    failed = sorted(set(re.findall(r"(?:FAIL|TIMEOUT|SIGABRT).*?::(\w+)$", text, re.M)))
    if "Summary" not in text:
        failed = ["does not build: " + " / ".join(re.findall(r"^error.*$", text, re.M))[:300]]
    return failed, time.time() - start
failed, took = run(" ".join(sorted({n for b in blocks for n in b[3].split()})))
print(f"macOS {version}, {len(blocks)} mistakes; without one:", failed, f"{took:.0f}s", flush=True)
if failed:
    sys.exit("tests that fail without a mistake show nothing")
for file, old, new, names in blocks:
    path = source / file
    text = path.read_text()
    if text.count(old) != 1:
        print("NOT FOUND ONCE:", file, old[:60], flush=True)
        continue
    path.write_text(text.replace(old, new))
    failed, took = run(names)
    path.write_text(text)
    print("caught " if failed else "MISSED ", file, " ".join(old.split())[:90], "=>", " ".join(new.split())[:70], "|", failed, f"{took:.0f}s", flush=True)
