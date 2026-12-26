# Prints how the installed browsers word a private window's title, in every language that they have.
# It never merges.
import glob, os, plistlib, re, struct, subprocess, sys

def pak(path):
    data = open(path, "rb").read()
    version = struct.unpack_from("<I", data)[0]
    if version == 5:
        encoding, count, aliases = struct.unpack_from("<BxxxHH", data, 4)
        at = 12
    elif version == 4:
        count, encoding = struct.unpack_from("<IB", data, 4)
        at = 9
    else:
        return {}
    coding = {1: "utf-8", 2: "utf-16-le"}.get(encoding, "utf-8")
    table = [struct.unpack_from("<HI", data, at + 6 * nth) for nth in range(count + 1)]
    return {key: data[start:after].decode(coding, "replace")
            for (key, start), (_, after) in zip(table, table[1:])}

def chromium(name, folder, wanted):
    print(f"\n=== the words of {name}")
    files = sorted(glob.glob(f"{folder}/*.lproj/locale.pak"))
    print(len(files), "languages in", folder)
    words = {os.path.basename(os.path.dirname(path))[:-6]: pak(path) for path in files}
    english = words.get("en") or words.get("en_US") or {}
    print(len(english), "texts in English")
    for key, text in sorted(english.items()):
        if len(text) < 90 and re.search(wanted, text):
            print(f"--- {key}: {text!r}")
            print("   ", " | ".join(f"{language}: {of.get(key)!r}" for language, of in words.items()))

def safari():
    print("\n=== the words of Safari")
    places = ["/System/Volumes/Preboot/Cryptexes/App", "/System/Cryptexes/App", "/System/Library/PrivateFrameworks", "/Applications/Safari.app"]
    seen = set()
    for place in places:
        for folder, _, names in os.walk(place):
            if "Safari" not in folder:
                continue
            for name in names:
                path = os.path.join(folder, name)
                if not name.endswith((".loctable", ".strings", ".stringsdict")) or os.path.realpath(path) in seen:
                    continue
                seen.add(os.path.realpath(path))
                try:
                    table = plistlib.load(open(path, "rb"))
                except Exception as error:
                    continue
                languages = table if name.endswith(".loctable") else {"-": table}
                english = languages.get("en") or languages.get("-") or {}
                if not isinstance(english, dict):
                    continue
                for key, text in english.items():
                    if isinstance(text, str) and len(text) < 60 and re.search("Private Browsing|in Private|%@.*Private", f"{key} {text}") and "%" in f"{key}{text}":
                        print(f"--- {path}\n    {key!r}: {text!r}")
                        print("   ", " | ".join(f"{language}: {of.get(key)!r}" for language, of in languages.items() if isinstance(of, dict)))

def firefox():
    print("\n=== the words of Firefox")
    for archive in glob.glob("/Applications/Firefox.app/Contents/Resources/**/omni.ja", recursive=True):
        names = subprocess.run(["unzip", "-Z1", archive], capture_output=True, text=True).stdout.split()
        found = [name for name in names if re.search(r"localization/.*/browser/(browser|branding/.*)\.ftl$", name)]
        print(archive, len(names), "files,", len(found), "of words")
        for name in found[:3]:
            text = subprocess.run(["unzip", "-p", archive, name], capture_output=True, text=True).stdout
            for block in re.split(r"\n\n", text):
                if re.search("title-private|title-default|browser-main-window", block):
                    print(f"--- {name}\n{block[:1800]}")

which = sys.argv[1]
if which == "chrome":
    chromium("Google Chrome", "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Framework.framework/Resources", r"^\$1.*(\(|- )(Incognito|Guest|Google Chrome|\$2)|^\$1 - \$2$|^\$1 \(Incognito\)")
elif which == "edge":
    chromium("Microsoft Edge", "/Applications/Microsoft Edge.app/Contents/Frameworks/Microsoft Edge Framework.framework/Resources", r"^\$1.*(\(|\[|- )(InPrivate|Incognito|Guest|Microsoft|\$2)|^\$1 - \$2$")
else:
    safari()
    firefox()
