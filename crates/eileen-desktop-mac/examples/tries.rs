//! tries <title of a window, or # and a process> <type of an element> <its name, or - for the first> <text>: puts a text into a field of
//! another app the way that Eileen does. It never merges.
#![allow(clippy::all, clippy::pedantic, clippy::restriction)]
#[cfg(target_os = "macos")]
fn main() {
    use eileen_desktop_mac::{MacAutomation, MacGrounding};
    use eileen_platform::{Automation as _, Deadline, Grounding as _, TreeLimits};
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [title, kind, name, text] = args.try_into().expect("four words");
    let windows = MacGrounding::system().windows(true).expect("no windows");
    let pid: Option<u32> = title.strip_prefix('#').and_then(|pid| pid.parse().ok());
    let hwnd: Option<i64> = title.strip_prefix('=').and_then(|hwnd| hwnd.parse().ok());
    let is_wanted = |window: &&eileen_contracts::desktop::WindowInfo| match (hwnd, pid) {
        (Some(hwnd), _) => window.hwnd == hwnd,
        (_, Some(pid)) => window.pid == pid,
        _ => window.title.get().starts_with(&title),
    };
    let Some(window) = windows.iter().find(is_wanted) else {
        println!("  no window {title:?} among {:?}", windows.iter().map(|w| w.title.get()).collect::<Vec<_>>());
        return;
    };
    let mac = MacAutomation::system();
    let limits = TreeLimits { max_depth: 64, max_nodes: 2_000 };
    let tree = match mac.tree(window.hwnd, limits, Deadline::UIA) {
        Ok(tree) => tree,
        Err(error) => { println!("  cannot be read: {error}"); return; }
    };
    let is_it = |info: &eileen_contracts::desktop::ElementInfo| info.control_type == kind && (name == "-" || name.split('|').any(|name| info.name.get() == name || info.automation_id.as_ref().is_some_and(|id| id.get().contains(name))));
    let Some(found) = tree.nodes.iter().find(|node| is_it(&node.info)) else {
        println!("  no {kind} {name:?} among {} elements of {:?}", tree.nodes.len(), window.title.get());
        for node in tree.nodes.iter().filter(|node| node.info.control_type == kind || node.info.control_type == "Edit").take(8) { println!("    {} {:?} {:?} {:?}", node.info.control_type, node.info.name.get(), node.info.automation_id.as_ref().map(|id| id.get().clone()), node.info.patterns); }
        return;
    };
    let from = std::time::Instant::now();
    let came = mac.set_value(&found.handle, &text, Deadline::after(std::time::Duration::from_secs(2)));
    let took = from.elapsed().as_millis();
    match came {
        Ok(checked) => println!("  {:?} {:?}: {} {} after {took} ms", window.title.get(), found.info.name.get(), checked.kind, checked.observed.get()),
        Err(error) => println!("  {:?} {:?}: {error} after {took} ms", window.title.get(), found.info.name.get()),
    }
}
#[cfg(not(target_os = "macos"))]
fn main() {}
