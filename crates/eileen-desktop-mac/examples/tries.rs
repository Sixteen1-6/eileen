//! tries index | apps <part of a name> | launch <name> | path <bundle> <id> | windows: what the crate says of the apps of this
//! Mac and does to them. It never merges.
#![allow(clippy::all, clippy::pedantic, clippy::restriction)]
#[cfg(target_os = "macos")]
fn main() {
    use eileen_contracts::ids::Personal;
    use eileen_desktop_mac::{MacApps, MacGrounding};
    use eileen_platform::{AppEntry, AppKind, Apps as _, Deadline, Grounding as _};
    use std::time::{Duration, Instant};
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let mac = MacApps::system();
    let open = |app: &AppEntry| {
        let from = Instant::now();
        let came = mac.launch(app);
        println!("  {:?} at {}: {came:?} after {} ms", app.name, app.path.as_ref().unwrap().get(), from.elapsed().as_millis());
        let Ok(pid) = came else { return };
        let from = Instant::now();
        let window = mac.main_window(pid, Deadline::after(Duration::from_secs(8)));
        println!("    its window: {window:?} after {} ms", from.elapsed().as_millis());
        let from = Instant::now();
        let listed = MacGrounding::system().windows(true).unwrap();
        println!("    a list after {} ms", from.elapsed().as_millis());
        for one in listed.iter().filter(|one| one.pid == pid) {
            println!("    {} {:?} {:?} front {} minimized {} away {}", one.hwnd, one.title.get(), one.frame_rect, one.is_foreground, one.is_minimized, one.is_cloaked);
        }
    };
    match words.as_slice() {
        ["index"] => for _ in 0..3 {
            let from = Instant::now();
            let apps = mac.index().unwrap();
            let took = from.elapsed().as_millis();
            let paths: std::collections::BTreeSet<_> = apps.iter().map(|app| app.path.as_ref().unwrap().get().clone()).collect();
            println!("  {} apps under {} names in {took} ms", paths.len(), apps.len());
        },
        ["apps", part] => {
            let apps = mac.index().unwrap();
            let mut last = String::new();
            for app in apps.iter().filter(|app| app.name.contains(part) || app.id.contains(part)) {
                let path = app.path.as_ref().unwrap().get();
                if last != *path { print!("\n  {} {} |", app.id, path); last = path.clone(); }
                print!(" {} |", app.name);
            }
            println!();
        }
        ["launch", name] => {
            let apps = mac.index().unwrap();
            let Some(app) = apps.iter().find(|app| app.name == *name || app.id == *name) else { println!("  there is no {name:?}"); return };
            open(app);
        }
        ["path", path, id] => open(&AppEntry { id: (*id).to_owned(), name: "Tried".to_owned(), kind: AppKind::Desktop, path: Some(Personal::new((*path).to_owned())) }),
        ["windows"] => {
            let from = Instant::now();
            let listed = MacGrounding::system().windows(true).unwrap();
            println!("  a first look in {} ms", from.elapsed().as_millis());
            for one in &listed {
                println!("  {} {} {:?} {}x{} front {} minimized {} away {} private {}", one.hwnd, one.process, one.title.get(), one.frame_rect.w, one.frame_rect.h, one.is_foreground, one.is_minimized, one.is_cloaked, one.is_private);
            }
        }
        other => panic!("{other:?}"),
    }
}
#[cfg(not(target_os = "macos"))]
fn main() {}
