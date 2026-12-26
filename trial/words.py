# Prints how a Chromium browser words the titles of its windows, in every language that it has. Only the
# wanted texts are decoded. It never merges.
import glob, os, re, struct, sys

def table(path):
    data = open(path, "rb").read()
    version = struct.unpack_from("<I", data)[0]
    if version == 5:
        encoding, count, aliases = struct.unpack_from("<BxxxHH", data, 4)
        at = 12
    elif version == 4:
        count, encoding = struct.unpack_from("<IB", data, 4)
        at = 9
        aliases = 0
    else:
        return data, "utf-8", {}
    coding = {1: "utf-8", 2: "utf-16-le"}.get(encoding, "utf-8")
    entries = list(struct.iter_unpack("<HI", data[at:at + 6 * (count + 1)]))
    places = {key: (start, after) for (key, start), (_, after) in zip(entries, entries[1:])}
    base = at + 6 * (count + 1)
    for key, index in struct.iter_unpack("<HH", data[base:base + 4 * aliases]):
        real = entries[index][0]
        places[key] = places[real]
    return data, coding, places

def text(of, key):
    data, coding, places = of
    if key not in places:
        return None
    start, after = places[key]
    return data[start:after].decode(coding, "replace")

name, folder, brand = sys.argv[1], sys.argv[2], re.escape(sys.argv[3])
files = {os.path.realpath(path) for path in glob.glob(f"{folder}/**/*.lproj/locale.pak", recursive=True)}
folders = sorted({os.path.dirname(os.path.dirname(path)) for path in files})
print(f"=== the words of {name}: {len(files)} files in {len(folders)} folders")
wanted = re.compile(
    rf"^\$1\W{{1,4}}{brand}$|^\$1 ?[\[(](InPrivate|Incognito|Private|Guest|Private Browsing)[\])]$|^\$1 - \$2$"
    rf"|^\$1 - {brand}.{{0,24}}$|^{brand} - \$1$|^\$1\W.{{0,20}}InPrivate\W{{0,3}}$"
)
for one in folders:
    words = {os.path.basename(os.path.dirname(path))[:-6]: table(path) for path in sorted(files) if path.startswith(one + "/")}
    english = words.get("en") or words.get("en_US") or words.get("en-US")
    print(f"--- {one.replace(folder, '')}: {len(words)} languages, {len(english[2]) if english else 'no'} English texts")
    if not english:
        continue
    shown = [text(english, key) for key in english[2] if english[2][key][1] - english[2][key][0] < 80]
    print("    English texts with a place and the brand:", [ascii(t) for t in shown if "$1" in t and ("InPrivate" in t or "Microsoft" in t)][:60])
    for key in sorted(english[2]):
        start, after = english[2][key]
        if after - start > 200:
            continue
        found = text(english, key)
        if wanted.search(re.sub("[\u200b-\u200f\u2060\u00ad\ufeff]", "", found).replace("\u00a0", " ")):
            print(f"--- {key}: {found!r}")
            others = {}
            for language, of in words.items():
                others.setdefault(text(of, key), []).append(language)
            for other, languages in others.items():
                print(f"    {ascii(other)}: {' '.join(languages)}")
