# Plants one mistake at a time, and prints which tests on real windows notice. Each block of mistakes.txt has a file,
# the text to replace, the new text and the tests to run. A test that fails without a mistake is left out. It never
# merges.
import pathlib, platform, re, subprocess, sys, time
source = pathlib.Path("crates/eileen-desktop-mac/src")
blocks = [b.split("\n==\n") for b in pathlib.Path("trial/mistakes.txt").read_text().strip("\n").split("\n--\n")]
version = platform.mac_ver()[0].split(".")[0]
part, parts = map(int, sys.argv[1].split("of"))
blocks = blocks[part::parts]
def run(names, without):
    start = time.time()
    leave = " and ".join(f"not test(/::{name}$/)" for name in without)
    command = ["cargo", "nextest", "run", "-p", "eileen-desktop-mac", "--locked", "--no-fail-fast", *names.split(), *(["-E", leave] if leave else [])]
    told = subprocess.run(command, capture_output=True, text=True)
    text = told.stdout + told.stderr
    failed = sorted(set(re.findall(r"(?:FAIL|TIMEOUT|SIGABRT|SIGSEGV|SIGBUS|SIGTRAP).*?::(\w+)$", text, re.M)))
    if "Summary" not in text:
        failed = ["does not build: " + " / ".join(re.findall(r"^error.*$", text, re.M))[:300]]
    return failed, time.time() - start
bad, took = run("-p eileen-supervisor " + " ".join(sorted({n for b in blocks for n in b[3].split() if not n.startswith("-") and n != "eileen-supervisor"})), [])
print(f"macOS {version}, {len(blocks)} mistakes; failing without one, so left out:", bad, f"{took:.0f}s", flush=True)
if any(name.startswith("does not build") for name in bad):
    sys.exit("nothing to see")
for file, old, new, names in blocks:
    path = source / file
    text = path.read_text()
    if text.count(old) != 1:
        print("NOT FOUND ONCE:", file, old[:60], flush=True)
        continue
    path.write_text(text.replace(old, new))
    failed, took = run(names, bad)
    path.write_text(text)
    print("caught " if failed else "MISSED ", file, " ".join(old.split())[:90], "=>", " ".join(new.split())[:70], "|", failed, f"{took:.0f}s", flush=True)
