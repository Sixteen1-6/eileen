//! What counts as a physical click, and what a click on the tray's mute item asks of the core.
//!
//! A menu command says nothing about where its click came from: `SendInput` and a mouse both
//! end in the same command. Raw Input does say, since an injected event carries no device
//! handle, so while the tray's menu is open the shell thread notes each button edge a device
//! made, and asks here whether one came just before the command. Muting needs no proof, because
//! stopping the microphone is always safe; only a click a device vouches for, on a menu that was
//! open, can start it again (BUILD.md sections 2.9 and 3.3.3).

use eileen_contracts::core_io::UserInput;

/// The id of the tray item whose click mutes or unmutes (`TrayItem::id`).
pub const MUTE_ITEM: &str = "mute";

/// How long before a menu command a device's button edge still vouches for it, in
/// milliseconds: the bound section 2.9 gives the hotkey chords.
pub(crate) const VOUCH_MS: u32 = 50;

/// Raw Input's button flags for the five buttons going down or up. The wheel bits are left
/// out: turning the wheel selects nothing.
const BUTTON_EDGES: u16 = 0x03FF;

/// Whether Raw Input's mouse button flags hold a button going down or up.
pub(crate) const fn is_button_edge(button_flags: u16) -> bool {
    button_flags & BUTTON_EDGES != 0
}

/// How many of a device's latest button edges are kept: a click's down and up, and room for an
/// edge that was handled after the command it would otherwise hide.
const EDGES_KEPT: usize = 4;

/// Whether the tray's menu is open, and the latest button edges a device made on it. Each is a
/// time and nothing else: no button, no position (check 25).
#[derive(Debug, Default)]
pub(crate) struct Clicks {
    /// From a click on the icon until a menu command or [`Self::menu_closed`]. Another process
    /// can post a menu command at any time, so without a menu that was open nothing vouches for
    /// one, however fresh the user's last click in some other app is.
    menu_open: bool,
    /// Message times in the wrapping milliseconds of `GetMessageTime`, newest first.
    device_edges: [Option<u32>; EDGES_KEPT],
}

impl Clicks {
    /// Notes a button edge seen at message time `at`. One without a device handle is
    /// injected, and one with no menu open belongs to something else; neither leaves a trace.
    pub(crate) const fn button_edge(&mut self, from_device: bool, at: u32) {
        if from_device && self.menu_open {
            self.device_edges.rotate_right(1);
            if let Some(newest) = self.device_edges.first_mut() {
                *newest = Some(at);
            }
        }
    }

    /// The tray icon was clicked, which opens its menu. The edges so far belong to that click,
    /// so they are spent: only a click made on the open menu can vouch for its command, and
    /// a selection injected right after a real click opened the menu cannot ride on it.
    pub(crate) const fn menu_opened(&mut self) {
        self.menu_open = true;
        self.device_edges = [None; EDGES_KEPT];
    }

    /// The menu was found closed with no command from it: the user dismissed it.
    pub(crate) const fn menu_closed(&mut self) {
        self.menu_open = false;
        self.device_edges = [None; EDGES_KEPT];
    }

    /// What a click on the tray item `item`, whose command has message time `at`, asks of
    /// the core: a toggle when a device vouches for it, otherwise only ever a mute. Items
    /// other than the mute item ask nothing yet.
    ///
    /// Any menu command closes the menu and spends the edges, so one physical click cannot
    /// carry a second, injected one. A command another thread `sent` never vouches: a sent
    /// message is not taken from the queue, so `at` is then the time of whatever message came
    /// before it, which may be the device's own edge.
    pub(crate) fn menu_click(&mut self, item: &str, at: u32, sent: bool) -> Option<UserInput> {
        let physical = !sent && self.device_edges.iter().flatten().any(|&edge| vouches(edge, at));
        self.menu_closed();
        if item != MUTE_ITEM {
            return None;
        }
        Some(if physical { UserInput::ToggleMute } else { UserInput::SetMute(true) })
    }
}

/// Whether an edge at `edge` came within [`VOUCH_MS`] before a command at `at`. The times
/// wrap every 49.7 days, so the age is taken by wrapping subtraction; an edge stamped after
/// the command gives a huge age and does not vouch.
const fn vouches(edge: u32, at: u32) -> bool {
    at.wrapping_sub(edge) <= VOUCH_MS
}

#[cfg(test)]
mod tests {
    use eileen_contracts::core_io::UserInput;

    use super::{Clicks, MUTE_ITEM, VOUCH_MS, is_button_edge};

    /// With the menu open, as a click on the icon leaves it.
    fn opened() -> Clicks {
        let mut clicks = Clicks::default();
        clicks.menu_opened();
        clicks
    }

    #[test]
    fn a_click_a_device_made_toggles_mute() {
        let mut clicks = opened();
        clicks.button_edge(true, 1_000);
        assert_eq!(
            clicks.menu_click(MUTE_ITEM, 1_004, false),
            Some(UserInput::ToggleMute),
            "physical"
        );
    }

    #[test]
    fn an_injected_click_can_mute_but_never_unmute() {
        let mut clicks = opened();
        assert_eq!(
            clicks.menu_click(MUTE_ITEM, 1_000, false),
            Some(UserInput::SetMute(true)),
            "no button edge at all"
        );
        clicks.menu_opened();
        clicks.button_edge(false, 2_000);
        assert_eq!(
            clicks.menu_click(MUTE_ITEM, 2_001, false),
            Some(UserInput::SetMute(true)),
            "an edge without a device handle"
        );
    }

    #[test]
    fn a_device_edge_vouches_only_just_before_the_command() {
        let mut clicks = opened();
        clicks.button_edge(true, 1_000);
        assert_eq!(
            clicks.menu_click(MUTE_ITEM, 1_000 + VOUCH_MS, false),
            Some(UserInput::ToggleMute),
            "at the bound"
        );
        clicks.menu_opened();
        clicks.button_edge(true, 1_000);
        assert_eq!(
            clicks.menu_click(MUTE_ITEM, 1_001 + VOUCH_MS, false),
            Some(UserInput::SetMute(true)),
            "one millisecond past it"
        );
        clicks.menu_opened();
        clicks.button_edge(true, 5_000);
        assert_eq!(
            clicks.menu_click(MUTE_ITEM, 4_990, false),
            Some(UserInput::SetMute(true)),
            "an edge stamped after the command"
        );
    }

    #[test]
    fn a_click_with_no_menu_open_vouches_for_nothing() {
        let mut clicks = Clicks::default();
        clicks.button_edge(true, 1_000);
        assert_eq!(
            clicks.menu_click(MUTE_ITEM, 1_001, false),
            Some(UserInput::SetMute(true)),
            "a command posted just after a real click in another app"
        );
        clicks.menu_opened();
        clicks.button_edge(true, 2_000);
        clicks.menu_closed();
        assert_eq!(
            clicks.menu_click(MUTE_ITEM, 2_001, false),
            Some(UserInput::SetMute(true)),
            "the click that dismissed the menu"
        );
        clicks.button_edge(true, 3_000);
        assert_eq!(
            clicks.menu_click(MUTE_ITEM, 3_001, false),
            Some(UserInput::SetMute(true)),
            "a click after it closed"
        );
    }

    #[test]
    fn one_physical_click_vouches_for_one_command() {
        let mut clicks = opened();
        clicks.button_edge(true, 1_000);
        assert_eq!(
            clicks.menu_click(MUTE_ITEM, 1_001, false),
            Some(UserInput::ToggleMute),
            "the click"
        );
        assert_eq!(
            clicks.menu_click(MUTE_ITEM, 1_002, false),
            Some(UserInput::SetMute(true)),
            "a second command riding on it"
        );
    }

    #[test]
    fn a_command_another_thread_sent_never_vouches() {
        let mut clicks = opened();
        clicks.button_edge(true, 1_000);
        assert_eq!(
            clicks.menu_click(MUTE_ITEM, 1_000, true),
            Some(UserInput::SetMute(true)),
            "a sent command carries the time of the edge before it"
        );
        assert_eq!(
            clicks.menu_click(MUTE_ITEM, 1_001, false),
            Some(UserInput::SetMute(true)),
            "and the sent command spent the edge"
        );
    }

    #[test]
    fn an_injected_edge_does_not_erase_a_device_edge() {
        let mut clicks = opened();
        clicks.button_edge(true, 1_000);
        clicks.button_edge(false, 1_002);
        assert_eq!(
            clicks.menu_click(MUTE_ITEM, 1_003, false),
            Some(UserInput::ToggleMute),
            "still vouched"
        );
    }

    #[test]
    fn opening_the_menu_spends_the_click_that_opened_it() {
        let mut clicks = opened();
        clicks.button_edge(true, 1_000);
        clicks.menu_opened();
        assert_eq!(
            clicks.menu_click(MUTE_ITEM, 1_010, false),
            Some(UserInput::SetMute(true)),
            "a selection injected just after a real click opened the menu"
        );
        clicks.menu_opened();
        clicks.button_edge(true, 2_000);
        assert_eq!(
            clicks.menu_click(MUTE_ITEM, 2_005, false),
            Some(UserInput::ToggleMute),
            "a click made on the open menu"
        );
    }

    #[test]
    fn an_edge_handled_after_the_command_does_not_hide_the_one_that_vouches() {
        let mut clicks = opened();
        clicks.button_edge(true, 1_000);
        clicks.button_edge(true, 1_020);
        assert_eq!(
            clicks.menu_click(MUTE_ITEM, 1_010, false),
            Some(UserInput::ToggleMute),
            "the edge at 1 000 vouches; the one at 1 020 came after the command"
        );
    }

    #[test]
    fn the_message_time_may_wrap_between_the_edge_and_the_command() {
        let mut clicks = opened();
        clicks.button_edge(true, u32::MAX - 3);
        assert_eq!(
            clicks.menu_click(MUTE_ITEM, 5, false),
            Some(UserInput::ToggleMute),
            "nine ms apart"
        );
    }

    #[test]
    fn other_items_ask_nothing_and_spend_the_edge() {
        let mut clicks = opened();
        clicks.button_edge(true, 1_000);
        assert_eq!(clicks.menu_click("about", 1_001, false), None, "not the mute item");
        assert_eq!(
            clicks.menu_click(MUTE_ITEM, 1_002, false),
            Some(UserInput::SetMute(true)),
            "the edge went with the first command"
        );
    }

    #[test]
    fn buttons_are_edges_and_the_wheel_is_not() {
        assert!(is_button_edge(0x0001), "left down");
        assert!(is_button_edge(0x0002), "left up");
        assert!(is_button_edge(0x0200), "button 5 up");
        assert!(!is_button_edge(0x0400), "the wheel");
        assert!(!is_button_edge(0x0800), "the horizontal wheel");
        assert!(!is_button_edge(0), "a move");
    }
}
