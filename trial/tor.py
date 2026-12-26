# Prints every text of a Chromium's language files that has Tor in it and a place for a title.
import pathlib, re, struct, sys, collections
found = collections.defaultdict(lambda: collections.defaultdict(set))
for path in pathlib.Path(sys.argv[1]).rglob("*.pak"):
    if not path.parent.name.endswith(".lproj"):
        continue
    data = path.read_bytes()
    if struct.unpack_from("<I", data)[0] != 5:
        continue
    encoding, count, _ = struct.unpack_from("<B3xHH", data, 4)
    entries = [struct.unpack_from("<HI", data, 12 + 6 * at) for at in range(count + 1)]
    coding = "utf-8" if encoding == 1 else "utf-16-le"
    needle = "Tor".encode(coding)
    for (key, start), (_, end) in zip(entries, entries[1:]):
        if needle not in data[start:end]:
            continue
        text = data[start:end].decode(coding, "replace")
        if re.search(r"\bTor\b", text) and len(text) < 60:
            found[key][text].add(path.parent.name[:-6])
for key, texts in sorted(found.items()):
    if any("$1" in text for text in texts) or any("en" in languages for languages in texts.values()):
        for text, languages in sorted(texts.items(), key=lambda each: -len(each[1]))[:4]:
            print(key, ascii(text), len(languages), " ".join(sorted(languages))[:40])
