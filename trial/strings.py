# Prints what Safari calls its own pages in a private window, in every language. It never merges.
import glob, os, plistlib, sys
folders = [
    "/System/Volumes/Preboot/Cryptexes/App/System/Library/StagedFrameworks/Safari/Safari.framework",
    "/System/Library/PrivateFrameworks/Safari.framework",
]
for folder in folders:
    tables = {}
    for path in glob.glob(f"{folder}/Versions/A/Resources/*.loctable"):
        with open(path, "rb") as file:
            for language, words in plistlib.load(file).items():
                if isinstance(words, dict):
                    tables.setdefault(os.path.basename(path)[:-9], {})[language] = words
    for path in glob.glob(f"{folder}/Versions/A/Resources/*.lproj/*.strings"):
        language = os.path.basename(os.path.dirname(path))[:-6]
        try:
            with open(path, "rb") as file:
                tables.setdefault(os.path.basename(path)[:-8], {})[language] = plistlib.load(file)
        except Exception as error:
            print(path, error)
    print(f"--- {folder}: {len(tables)} tables")
    for table, languages in sorted(tables.items()):
        english = languages.get("en") or languages.get("English") or languages.get("en_GB") or {}
        for key, value in sorted(english.items()):
            text = value if isinstance(value, str) else ""
            named = f"{key} {text}"
            own = text in ("Start Page", "Untitled", "Failed to open page", "Top Sites", "Loading") or key in ("Start Page", "Untitled")
            if not (own or ("Private Browsing" in named and len(text) < 60 and ("%" in named or "Start Page" in named or "Untitled" in named))):
                continue
            print(f"{table} | {key!r} = {text!r}")
            for language in ("ja", "ko", "de", "zh_CN", "zh_TW", "fr", "th", "ar"):
                print(f"    {language}: {languages.get(language, {}).get(key)!r}", end="")
            print()
            if "Private Browsing" in named:
                missing = [language for language, words in languages.items() if key not in words]
                print(f"    not in: {' '.join(sorted(missing))}")
