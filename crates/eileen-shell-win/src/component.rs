//! What Windows brings to the shell component: [`WinShell`] as the host, a named thread, and the
//! log. The rules are `eileen_platform::shell_component`'s, tested on every OS.
//!
//! Two things to know before changing it:
//!
//! - The component claims `EffectFamily::Hud` for the mute while no HUD process does, so the log
//!   has no `effect.unserved` line for the rest of a snapshot, which is shown nowhere. A HUD
//!   client that claims it needs another way to the mute here first: the driver refuses a family
//!   two components claim.
//! - The tray has no "Quit", since no input and no port lets a component end the run
//!   (`docs/wp/WP2-runtime.md`, `wp2/shell-win-component`).

use std::sync::Arc;

use eileen_contracts::config::HotkeysConfig;
use eileen_contracts::ports::Component;
use eileen_platform::shell_component::{self, MuteControls, ShellParts, ShellReport, Way};
use eileen_trace::names;

use crate::{MUTE_HOTKEY, MUTE_ITEM, WinShell};

/// The component over a shell started when the runtime starts it, with the settings' default
/// chord until settings load.
pub(crate) fn component() -> Box<dyn Component> {
    shell_component::component(ShellParts {
        open: Box::new(WinShell::start),
        spawn: |name, work| eileen_stdx::thread::spawn_named(name, work),
        report: Arc::new(log),
        mute: MuteControls {
            chord: HotkeysConfig::default().mute,
            hotkey: MUTE_HOTKEY,
            item: MUTE_ITEM,
        },
    })
}

fn log(report: ShellReport) {
    match report {
        ShellReport::NotStarted(why) => tracing::warn!(
            name: names::SHELL_UNSERVED,
            part = "shell",
            reason = %why,
            "the run has no tray and no mute hotkey until the shell starts",
        ),
        ShellReport::NoToasts(why) => tracing::warn!(
            name: names::SHELL_UNSERVED,
            part = "toasts",
            reason = %why,
            "a toast was not shown",
        ),
        ShellReport::Mutes(mutes) if mutes.hotkey == Way::Ready && mutes.tray == Way::Ready => {
            tracing::info!(
                name: names::SHELL_MUTES,
                hotkey = %mutes.hotkey,
                tray = %mutes.tray,
                "the hotkey and the tray mute and unmute",
            );
        }
        ShellReport::Mutes(mutes) => tracing::warn!(
            name: names::SHELL_MUTES,
            hotkey = %mutes.hotkey,
            tray = %mutes.tray,
            "a way to mute and unmute is missing",
        ),
    }
}

#[cfg(test)]
mod tests;
