# Prints how Edge words the titles of its windows, in every language that it has. It never merges.
import glob, os, re, sys, collections
sys.argv = ["words.py", "", "", ""] + sys.argv[1:]
source = open("trial/words.py").read().split("name, folder, brand")[0]
exec(source)
folder = sys.argv[4]
paks = sorted({os.path.realpath(p) for p in glob.glob(f"{folder}/**/*.pak", recursive=True)}, key=os.path.getsize)
print(len(paks), "files;", [(p.replace(folder, "")[-60:], os.path.getsize(p)) for p in paks if ".lproj" not in p][:30])
english = [p for p in paks if re.search(r"/en(_US|-US|_GB)?\.lproj/", p)]
print("English:", [(p.replace(folder, ""), os.path.getsize(p)) for p in english])
strip = lambda t: re.sub("[\u200b-\u200f\u2060\u00ad\ufeff\u202a-\u202e]", "", t).replace("\u00a0", " ")
keys = {}
for path in english[:2]:
    of = table(path)
    data, coding, places = of
    print(path.replace(folder, ""), "coding", coding, len(places), "texts, first:", [ascii(text(of, k))[:60] for k in sorted(places)[:6]])
    for key in sorted(places):
        start, after = places[key]
        if after - start > 160: continue
        found = strip(text(of, key))
        if ("InPrivate" in found and len(found) < 40) or re.fullmatch(r"\W*(\$1|\{0\}|%1|%s)\W{1,5}(\$2|\{1\}|%2|%s|Microsoft Edge.*)\W*", found) or (re.search(r"\$1|\{0\}", found) and ("InPrivate" in found or "Edge" in found) and len(found) < 60):
            keys[key] = found
print(len(keys), "texts to look at")
languages = [p for p in paks if p.endswith(".lproj/locale.pak")]
tables = {os.path.basename(os.path.dirname(p))[:-6]: table(p) for p in languages}
for key, found in keys.items():
    print(f"--- {key}: {found!r}")
    if not ("$1" in found and len(found) < 40): continue
    others = collections.defaultdict(list)
    for language, of in tables.items():
        if key in of[2]: others[ascii(strip(text(of, key)))].append(language)
    for other, which in others.items(): print(f"    {other}: {' '.join(which)[:160]}")
