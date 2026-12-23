//! Local workspace identity. No account process, login session or browser callback.
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::text::Line;
use serde_json::Value;
use crate::app::App;
use crate::modal::{Modal, PickerKind};
use crate::picker::{Picker, Row};

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Status {
    #[default] Unknown,
    SignedOut,
    SignedIn { offline: bool, email: Option<String> },
}

#[derive(Default)]
pub struct State {
    pub status: Status,
    entry_required: bool,
}

pub fn entry_required(app: &App) -> bool { app.account.entry_required && !app.headless }
pub fn entry_idle(app: &App) -> bool { entry_required(app) }

// OS welcome tests can still exercise a locked workspace with only its Wi-Fi form visible.
#[cfg(test)]
pub fn begin_entry(app: &mut App) {
    app.account.entry_required = true;
    enforce_entry(app);
}

pub fn daemon_status(app: &mut App, status: &Value) {
    if status["signedIn"] == false { app.account.status = Status::SignedOut; }
}

pub fn enforce_entry(app: &mut App) {
    if entry_required(app) && crate::os_welcome::entry_wifi(app).is_none()
        && !matches!(app.modal, Some(Modal::Picker { kind: PickerKind::Account, .. })) {
        open(app);
    }
}

pub fn entry_input(app: &mut App, event: &crossterm::event::Event) -> bool {
    if !entry_required(app) { return false }
    if let Some(pane) = crate::os_welcome::entry_wifi(app) {
        return crate::input::system_form_input(app, pane, event);
    }
    true
}

pub fn label(app: &App) -> &'static str {
    if app.account.status == Status::SignedOut { "Local" } else { "Account" }
}

/// The side bar's account button: whose account it is — the email's name, its domain left off
/// (`tuan.dev` for tuan.dev@company.invalid) — once the email is known, else [label].
pub fn button(app: &App) -> String {
    match &app.account.status {
        Status::SignedIn { email: Some(email), .. } => email.split_once('@').map_or(email.as_str(), |(name, _)| name).to_string(),
        _ => label(app).to_string(),
    }
}

pub fn open(app: &mut App) {
    crate::input::picker(app, PickerKind::Account, "This computer", "");
}

pub(crate) fn identity_changed(app: &mut App) {
    app.account.status = Status::SignedOut;
}

pub fn fill(_: &App, picker: &mut Picker) {
    picker.set_rows(vec![Row::new("account:local", "This computer")]);
}

pub fn preview(_: &App, _: &str) -> Vec<Line<'static>> {
    vec![Line::raw("Use Harness locally without signing in.")]
}

pub fn draw(buf: &mut Buffer, app: &App, body: Rect, picker: &mut Picker) -> Option<Position> {
    use crate::settings;
    let c = settings::chrome();
    settings::backdrop(buf, body, c.backdrop);
    picker.screen_area.set(body);
    let title = if entry_required(app) { "Workspace locked" } else { "This computer" };
    settings::put(buf, body.x, body.y, body.width, title, c.base);
    if body.height > 1 && !entry_required(app) {
        settings::put(buf, body.x, body.y + 1, body.width, "Use Harness locally without signing in. Esc to close.", c.muted);
    }
    None
}

pub fn choose(app: &mut App, _: Picker, _: &str) {
    app.modal = None;
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc;

    fn app() -> App {
        let (sink, _) = mpsc::unbounded_channel();
        let mut app = App::new(19789, sink, (100, 30));
        app.account.status = Status::SignedOut;
        app
    }

    /// The side bar's account button says whose it is: the email's name, not its domain.
    #[test]
    fn the_account_button_says_the_username() {
        let mut app = app();
        assert_eq!(button(&app), "Local");
        app.account.status = Status::SignedIn { offline: false, email: None };
        assert_eq!(button(&app), "Account", "until the email is known");
        app.account.status = Status::SignedIn { offline: false, email: Some("tuan.dev@company.invalid".into()) };
        assert_eq!(button(&app), "tuan.dev");
    }

    #[test]
    fn local_entry_needs_no_login_or_account_probe() {
        let mut app = app();
        daemon_status(&mut app, &serde_json::json!({"signedIn": false}));
        enforce_entry(&mut app);
        assert!(!entry_required(&app));
        assert!(app.modal.is_none());
        open(&mut app);
        let Some(Modal::Picker { picker, .. }) = &app.modal else { panic!("local settings") };
        assert_eq!(picker.current_id().as_deref(), Some("account:local"));
    }
}
