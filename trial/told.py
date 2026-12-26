# Prints what `eileen-desktop call desktop_windows` says of the windows of some processes. It never merges.
import json, sys
wanted = {int(pid) for pid in sys.argv[1:] if pid.isdigit()}
text = sys.stdin.read()
try:
    windows = json.loads(text)
    windows = windows.get("windows", windows) if isinstance(windows, dict) else windows
except ValueError:
    print("  ours:", text[:600])
    sys.exit()
for window in windows:
    window = window.get("window", window)
    if not wanted or window.get("pid") in wanted:
        marks = [mark for mark in ("is_foreground", "is_minimized", "is_cloaked", "is_private") if window.get(mark)]
        print("  ours:", window.get("hwnd"), window.get("process"), ascii(window.get("title")), " ".join(marks), window.get("frame_rect"))
