//! A private host belongs to the URL rule. Keep it in the cache and clear it before serde
//! writes a tool result. Borrow the original when there is nothing to hide.

use std::borrow::Cow;

use serde::{Serialize, Serializer};

use crate::desktop::{DesktopChange, DesktopDelta, DesktopState, WindowInfo};

const fn has_private_host(window: &WindowInfo) -> bool {
    window.is_private && window.url_host.is_some()
}

fn visible(window: &WindowInfo) -> Cow<'_, WindowInfo> {
    let mut result = Cow::Borrowed(window);
    if has_private_host(window) {
        result.to_mut().url_host = None;
    }
    result
}

pub(super) fn window<S: Serializer>(window: &WindowInfo, serializer: S) -> Result<S::Ok, S::Error> {
    visible(window).serialize(serializer)
}

pub(super) fn list<S: Serializer>(
    windows: &[WindowInfo],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(windows.iter().map(visible))
}

#[expect(clippy::ref_option, reason = "serde passes the optional snapshot by reference")]
pub(super) fn snapshot<S: Serializer>(
    state: &Option<DesktopState>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let Some(state) = state else { return serializer.serialize_none() };
    if !state.windows.iter().any(has_private_host) {
        return serializer.serialize_some(state);
    }
    let mut result = state.clone();
    for window in &mut result.windows {
        if has_private_host(window) {
            window.url_host = None;
        }
    }
    serializer.serialize_some(&result)
}

pub(super) fn delta<S: Serializer>(delta: &DesktopDelta, serializer: S) -> Result<S::Ok, S::Error> {
    use DesktopChange::{WindowChanged, WindowOpened};

    if !delta.changes.iter().any(|change| {
        matches!(change, WindowOpened(window) | WindowChanged(window) if has_private_host(window))
    }) {
        return delta.serialize(serializer);
    }
    let mut result = delta.clone();
    for change in &mut result.changes {
        if let WindowOpened(window) | WindowChanged(window) = change
            && has_private_host(window)
        {
            window.url_host = None;
        }
    }
    result.serialize(serializer)
}
