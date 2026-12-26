# The pages of System Settings by their identifiers, and what those that guard something are called in
# thirteen languages. It never merges.
import pathlib, plistlib, re
WANTED = re.compile(r"privacy|security|touch|users|password|sharing|login|lock|profile|management|account|appleid|family|wallet|vpn|network|update|time machine|startup|passcode|extensions", re.I)
LANGUAGES = ["en", "de", "fr", "es", "it", "pt_BR", "pt_PT", "nl", "pl", "ru", "ja", "zh_CN", "zh_TW", "ko"]
def read(path):
    try:
        return plistlib.loads(path.read_bytes())
    except Exception:
        return {}
for bundle in sorted(pathlib.Path("/System/Library/ExtensionKit/Extensions").glob("*.appex")):
    info = read(bundle / "Contents/Info.plist")
    point = info.get("EXAppExtensionAttributes", {}).get("EXExtensionPointIdentifier", "")
    if "Settings" not in point and "preference" not in point.lower():
        continue
    words = read(bundle / "Contents/Resources/InfoPlist.loctable")
    name = lambda language: next((words[language][key] for key in ("CFBundleDisplayName", "CFBundleName") if language in words and key in words[language]), None)
    own = info.get("CFBundleDisplayName") or info.get("CFBundleName")
    line = f"  {info.get('CFBundleIdentifier')} | {name('en') or own}"
    if WANTED.search(line):
        line += " | " + " | ".join(f"{language}={name(language) or name(language.split('_')[0])}" for language in LANGUAGES[1:])
    print(line)
