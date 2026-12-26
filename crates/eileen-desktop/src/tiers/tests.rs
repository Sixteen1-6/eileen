//! Table tests of the tier decisions (WP5 acceptance 10): the categories, keys, send-like words
//! and the Redactor on the path a tool call takes.

use std::slice;
use std::sync::Arc;

use eileen_contracts::config::{DictationConfig, HotkeysConfig};
use eileen_contracts::desktop::{ElementInfo, Rect, WindowRef};
use eileen_contracts::ids::Untrusted;
use eileen_contracts::jobs::Tier;
use eileen_trace::redact::{Redactor, SecretKind};
use proptest::prelude::*;

use super::{Assessment, Input, Reason, Target, TierRules};
use crate::categories::{AppCategories, Category, WindowFacts};
use crate::keys::{Blocked, Chord, HotkeyRole, KeyPolicy};
use crate::send_like::SendLikeWords;

fn rules() -> TierRules {
    let hotkeys = HotkeysConfig {
        approve: Some("ctrl+alt+y".to_owned()),
        deny: Some("ctrl+alt+n".to_owned()),
        hands_off: Some("ctrl+alt+h".to_owned()),
        ..HotkeysConfig::default()
    };
    let keys = KeyPolicy::new(&hotkeys, &DictationConfig::default());
    TierRules::new(keys, SendLikeWords::builtin().unwrap(), Arc::new(Redactor::new()))
}

fn category(window: &WindowFacts<'_>) -> Option<Category> {
    AppCategories::builtin().unwrap().classify(window)
}

fn element(control_type: &str, name: &str) -> ElementInfo {
    ElementInfo {
        control_type: control_type.to_owned(),
        name: Untrusted::new(name.to_owned()),
        automation_id: None,
        rect: Rect::default(),
        patterns: Vec::new(),
        is_password: false,
        window: WindowRef { hwnd: 1, pid: 2 },
    }
}

fn keys(text: &str) -> Input<'static> {
    Input::Keys(Chord::parse(text).unwrap())
}

fn allowed(category: Option<Category>, element: Option<&ElementInfo>) -> Target<'_> {
    Target { category, element, app_allowed: true, ..Target::default() }
}

fn assess(target: &Target<'_>, input: &Input<'_>) -> Assessment {
    rules().assess(Tier::Reversible, target, input)
}

#[test]
fn enter_and_a_send_like_click_in_a_mail_app_are_tier_two() {
    let mail = category(&WindowFacts { process: "thunderbird.exe", ..WindowFacts::default() });
    assert_eq!(mail, Some(Category::Mail), "the fixture's process is in the mail category");
    let body = element("Document", "Message body");
    let send = element("Button", "Send");
    let cases = [
        (allowed(mail, Some(&body)), keys("enter"), Reason::SendsMessage(Category::Mail)),
        (allowed(mail, Some(&body)), keys("ctrl+enter"), Reason::SendsMessage(Category::Mail)),
        (allowed(mail, Some(&send)), Input::Invoke, Reason::SendLikeControl),
        (allowed(mail, Some(&send)), Input::Click, Reason::SendLikeControl),
        (allowed(mail, None), Input::Click, Reason::UnreadableControl(Category::Mail)),
        (allowed(mail, Some(&body)), keys("alt+enter"), Reason::SendsMessage(Category::Mail)),
        (
            allowed(mail, Some(&body)),
            keys("ctrl+shift+enter"),
            Reason::SendsMessage(Category::Mail),
        ),
        (
            allowed(mail, Some(&body)),
            Input::Text("Thanks!\n"),
            Reason::SendsMessage(Category::Mail),
        ),
    ];
    for (target, input, reason) in cases {
        let assessment = assess(&target, &input);
        assert_eq!(assessment.tier, Tier::Consequential, "{input:?}");
        assert_eq!(assessment.reasons, [reason], "{input:?}");
    }
    for input in [keys("shift+enter"), keys("ctrl+b"), Input::Text("Thanks!"), Input::Pointer] {
        let assessment = assess(&allowed(mail, Some(&body)), &input);
        assert_eq!(assessment.tier, Tier::Reversible, "{input:?} sends nothing");
    }
}

#[test]
fn enter_in_a_browser_window_whose_title_marks_a_chat_site_is_tier_two() {
    let title = "general (Channel) - Acme - Slack - Google Chrome";
    let chat = category(&WindowFacts { process: "chrome.exe", title, ..WindowFacts::default() });
    assert_eq!(chat, Some(Category::Chat), "the title marks a chat site");
    let field = element("Edit", "Message #general");
    let assessment = assess(&allowed(chat, Some(&field)), &keys("enter"));
    assert_eq!(assessment.tier, Tier::Consequential, "Enter sends");
    assert_eq!(assessment.reasons, [Reason::SendsMessage(Category::Chat)], "why");
}

#[test]
fn enter_or_space_on_a_focused_send_like_button_presses_it_in_any_app() {
    let order = element("Button", "Place order");
    let target = allowed(None, Some(&order));
    for input in [keys("enter"), keys("space"), Input::Text(" "), Input::Text("\n")] {
        let assessment = assess(&target, &input);
        assert_eq!(assessment.tier, Tier::Consequential, "{input:?}");
        assert_eq!(assessment.reasons, [Reason::SendLikeControl], "{input:?}");
    }
    assert_eq!(assess(&target, &keys("tab")).tier, Tier::Reversible, "Tab only moves focus");
    let recipients = element("Edit", "Send to");
    let field = allowed(None, Some(&recipients));
    for input in [keys("space"), Input::Text("Ana Lima")] {
        assert_eq!(assess(&field, &input).tier, Tier::Reversible, "{input:?} types in a field");
    }
}

#[test]
fn a_click_on_an_unnamed_icon_reads_the_button_it_sits_in() {
    let chat = Some(Category::Chat);
    let icon = element("Image", "");
    let send = element("Button", "Send");
    let bold = element("Button", "Bold");
    let in_send = Target { reached: slice::from_ref(&send), ..allowed(chat, Some(&icon)) };
    let assessment = assess(&in_send, &Input::Click);
    assert_eq!(assessment.reasons, [Reason::SendLikeControl], "the container reads Send");
    let anywhere = Target { reached: slice::from_ref(&send), ..allowed(None, Some(&icon)) };
    assert_eq!(assess(&anywhere, &Input::Click).reasons, [Reason::SendLikeControl], "any app");
    let lone = assess(&allowed(chat, Some(&icon)), &Input::Click);
    assert_eq!(lone.reasons, [Reason::UnreadableControl(Category::Chat)], "nobody can read it");
    assert_eq!(lone.tier, Tier::Consequential, "it may be the send button");
    let in_bold = Target { reached: slice::from_ref(&bold), ..allowed(chat, Some(&icon)) };
    assert_eq!(assess(&in_bold, &Input::Click).tier, Tier::Reversible, "a named container");
    assert_eq!(assess(&allowed(None, Some(&icon)), &Input::Click).tier, Tier::Reversible, "no app");
    let compose = element("Edit", "");
    let recipients = element("Edit", "Send to");
    for field in [&compose, &recipients] {
        let assessment = assess(&allowed(chat, Some(field)), &Input::Click);
        assert_eq!(assessment.tier, Tier::Reversible, "a click into a field presses nothing");
    }
}

/// A mail in a list shows who wrote it and what about. That is no name of a button, but an id that
/// its app gave it is.
#[test]
fn what_a_row_shows_is_not_what_a_press_on_it_does() {
    let mail = Some(Category::Mail);
    let [row, by_id] = [None, Some("btn-delete")].map(|id| ElementInfo {
        automation_id: id.map(|id| Untrusted::new(id.to_owned())),
        ..element("DataItem", "Ana Confirm your order")
    });
    let shown = |row| Target { is_content: true, ..allowed(mail, Some(row)) };
    assert_eq!(assess(&shown(&row), &Input::Invoke).reasons, [], "it can be read");
    let named = assess(&allowed(mail, Some(&row)), &Input::Invoke);
    assert_eq!(named.reasons, [Reason::SendLikeControl], "a name says what it does");
    let [archive, delete] = ["Archive", "Delete"].map(|name| element("Button", name));
    for (reached, reasons) in
        [([&archive, &archive], vec![]), ([&archive, &delete], vec![Reason::SendLikeControl])]
    {
        let reached = reached.map(Clone::clone);
        let target = Target { reached: &reached, ..shown(&row) };
        assert_eq!(assess(&target, &Input::Invoke).reasons, reasons, "{reached:?}");
    }
    assert_eq!(assess(&shown(&by_id), &Input::Invoke).reasons, [Reason::SendLikeControl], "an id");
}

#[test]
fn enter_on_a_page_of_unknown_category_depends_on_the_field() {
    let page = Some(Category::Browser);
    let area = Target { multi_line: Some(true), ..allowed(page, None) };
    let field = element("Edit", "Comment");
    let one_line = Target { multi_line: Some(false), ..allowed(page, Some(&field)) };
    let unknown_lines = allowed(page, Some(&field));
    let button = element("Button", "Next");
    let cases = [
        (area, Tier::Consequential, "a field of several lines"),
        (unknown_lines, Tier::Consequential, "lines unknown"),
        (one_line, Tier::Reversible, "section 2.6 tiers only fields of several lines"),
        (allowed(page, Some(&button)), Tier::Reversible, "not editable"),
    ];
    for (target, tier, why) in cases {
        assert_eq!(assess(&target, &keys("enter")).tier, tier, "{why}");
    }
}

#[test]
fn shift_delete_and_eileens_hotkeys_follow_the_key_policy() {
    let target = allowed(None, None);
    let cases = [
        ("shift+delete", Tier::Consequential, Reason::PermanentDelete),
        (
            "ctrl+alt+y",
            Tier::Blocked,
            Reason::BlockedChord(Blocked::EileenHotkey(HotkeyRole::Approve)),
        ),
        (
            "ctrl+alt+m",
            Tier::Blocked,
            Reason::BlockedChord(Blocked::EileenHotkey(HotkeyRole::Mute)),
        ),
        ("win+l", Tier::Blocked, Reason::BlockedChord(Blocked::LockScreen)),
        ("alt+f4", Tier::Blocked, Reason::BlockedChord(Blocked::CloseUnopenedWindow)),
    ];
    for (chord, tier, reason) in cases {
        let assessment = assess(&target, &keys(chord));
        assert_eq!(assessment.tier, tier, "{chord}");
        assert_eq!(assessment.reasons, [reason], "{chord}");
    }
    let own = Target { opened_by_job: true, ..target };
    assert_eq!(assess(&own, &keys("alt+f4")).tier, Tier::Reversible, "its own window");
}

#[test]
fn typed_text_with_a_card_or_a_secret_is_refused_on_every_redactor_pattern() {
    let field = element("Edit", "Notes");
    let target = allowed(None, Some(&field));
    let cases = [
        ("card 4111 1111 1111 1111 thanks", SecretKind::CardNumber),
        ("4111-1111-1111-1111 123", SecretKind::CardNumber),
        ("key sk-ant-api03-AbCdEfGhIjKlMnOpQrStUv rest", SecretKind::ApiKey),
        ("ghp_abcdefghijklmnopqrstuvwxyz0123456789", SecretKind::GithubToken),
        ("token xoxb-1234567890-abcdef", SecretKind::SlackToken),
        ("AKIAABCDEFGHIJKLMNOP", SecretKind::AwsKey),
        ("auth eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.c2lnbmF0dXJl ok", SecretKind::Jwt),
        (
            "-----BEGIN RSA PRIVATE KEY-----\nMIIEow\n-----END RSA PRIVATE KEY-----",
            SecretKind::PrivateKey,
        ),
        (
            "-----BEGIN RSA PRIVATE KEY-----\\nMIIEow\\n-----END RSA PRIVATE KEY-----",
            SecretKind::PrivateKey,
        ),
    ];
    for (text, kind) in cases {
        let assessment = assess(&target, &Input::Text(text));
        assert_eq!(assessment.tier, Tier::Blocked, "{text}");
        assert_eq!(assessment.reasons, [Reason::Secret(kind)], "{text}");
    }
    for text in ["card ending 1111, thanks", "order 4111 1111 1111 1112 shipped"] {
        let plain = assess(&target, &Input::Text(text));
        assert_eq!(plain.tier, Tier::Reversible, "{text}: no secret, and no Luhn-valid card");
        assert_eq!(plain.reasons, [], "{text}");
    }
}

#[test]
fn a_literal_registered_with_the_redactor_is_refused_too() {
    let redactor = Arc::new(Redactor::new());
    let rules = TierRules::new(
        KeyPolicy::default(),
        SendLikeWords::builtin().unwrap(),
        Arc::clone(&redactor),
    );
    let _guard = redactor.add_literal("correct horse battery staple").unwrap();
    let field = element("Edit", "Notes");
    let assessment = rules.assess(
        Tier::Reversible,
        &allowed(None, Some(&field)),
        &Input::Text("it is correct horse battery staple"),
    );
    assert_eq!(assessment.reasons, [Reason::Secret(SecretKind::Literal)], "a seen password");
}

#[test]
fn password_fields_take_no_text_and_no_keys() {
    let mut password = element("Edit", "Password");
    password.is_password = true;
    let target = allowed(None, Some(&password));
    for input in [Input::Text("hunter2"), keys("enter"), keys("a")] {
        let assessment = assess(&target, &input);
        assert_eq!(assessment.tier, Tier::Blocked, "{input:?}");
        assert!(assessment.reasons.contains(&Reason::PasswordField), "{input:?}");
    }
    assert_eq!(assess(&target, &Input::Click).tier, Tier::Reversible, "a click writes nothing");
    let notes = element("Edit", "Notes");
    let focused = Target { focused_password: true, ..allowed(None, Some(&notes)) };
    for input in [Input::Text("hunter2"), keys("a")] {
        let assessment = assess(&focused, &input);
        assert_eq!(assessment.reasons, [Reason::PasswordField], "{input:?} while one has focus");
    }
}

#[test]
fn any_input_to_a_terminal_a_system_tool_or_a_settings_security_page_is_tier_two() {
    let terminal =
        category(&WindowFacts { process: "WindowsTerminal.exe", ..WindowFacts::default() });
    let run =
        category(&WindowFacts { process: "explorer.exe", title: "Run", ..WindowFacts::default() });
    let field = element("Edit", "Open");
    for input in [Input::Text("dir"), keys("enter"), Input::Invoke, Input::Click, Input::Pointer] {
        for (target, reason) in [
            (allowed(terminal, Some(&field)), Reason::SensitiveApp(Category::Terminal)),
            (allowed(run, Some(&field)), Reason::SensitiveApp(Category::System)),
            (
                Target { security_settings: true, ..allowed(None, Some(&field)) },
                Reason::SecuritySettings,
            ),
        ] {
            let assessment = assess(&target, &input);
            assert_eq!(assessment.tier, Tier::Consequential, "{input:?}, {reason:?}");
            assert!(assessment.reasons.contains(&reason), "{input:?}, {reason:?}");
        }
    }
}

#[test]
fn an_app_without_the_users_grant_asks_first() {
    let field = element("Edit", "Notes");
    let target = Target { app_allowed: false, ..allowed(None, Some(&field)) };
    let assessment = assess(&target, &Input::Text("hello"));
    assert_eq!(assessment.tier, Tier::Consequential, "the per-app question");
    assert_eq!(assessment.reasons, [Reason::AppNotAllowed], "why");
    let granted = assess(&allowed(None, None), &Input::Text("hello"));
    assert_eq!(granted.tier, Tier::Reversible, "with the grant, an unknown element keeps the base");
}

#[test]
fn keeps_every_reason_and_the_highest_tier() {
    let mut password = element("Edit", "Password");
    password.is_password = true;
    let mail = Some(Category::Mail);
    let target = Target { app_allowed: false, ..allowed(mail, Some(&password)) };
    let assessment = assess(&target, &Input::Text("4111 1111 1111 1111\n"));
    assert_eq!(assessment.tier, Tier::Blocked, "the highest");
    assert_eq!(
        assessment.reasons,
        [
            Reason::PasswordField,
            Reason::Secret(SecretKind::CardNumber),
            Reason::SendsMessage(Category::Mail),
            Reason::AppNotAllowed,
        ],
        "every rule that fired, in order"
    );
    let base = rules().assess(Tier::Consequential, &allowed(None, None), &Input::Pointer);
    assert_eq!(base.tier, Tier::Consequential, "never below the base");
}

proptest! {
    #[test]
    fn no_rule_lowers_a_tier_and_the_refusals_always_hold(
        text in any::<String>(),
        chord in prop::sample::select(vec![
            "enter", "ctrl+enter", "shift+enter", "space", "a", "shift+delete", "ctrl+alt+y",
            "win+l", "alt+f4",
        ]),
        kind in 0_u8..5,
        base in prop::sample::select(vec![Tier::Observe, Tier::Reversible, Tier::Consequential]),
        category in prop::option::of(prop::sample::select(vec![
            Category::Mail, Category::Chat, Category::Social, Category::Terminal,
            Category::System, Category::Recorder, Category::Browser,
        ])),
        control_type in prop::sample::select(vec!["Edit", "Document", "Button", "Image"]),
        name in prop::sample::select(vec!["", "Send", "Notes", "Place order"]),
        has_element in any::<bool>(),
        security_settings in any::<bool>(),
        app_allowed in any::<bool>(),
        focused_password in any::<bool>(),
    ) {
        let rules = rules();
        let field = element(control_type, name);
        let input = match kind {
            0 => keys(chord),
            1 => Input::Text(&text),
            2 => Input::Invoke,
            3 => Input::Click,
            _ => Input::Pointer,
        };
        let target = Target {
            category,
            security_settings,
            element: has_element.then_some(&field),
            app_allowed,
            focused_password,
            ..Target::default()
        };
        let assessment = rules.assess(base, &target, &input);
        prop_assert!(assessment.tier >= base, "{:?}", assessment);
        let blocking = assessment.reasons.iter().any(|reason| reason.tier() == Tier::Blocked);
        prop_assert_eq!(assessment.tier == Tier::Blocked, blocking, "{:?}", assessment);
        let sensitive = !app_allowed
            || security_settings
            || matches!(category, Some(Category::Terminal | Category::System));
        if sensitive {
            prop_assert!(assessment.tier >= Tier::Consequential, "{:?}", assessment);
        }
        if focused_password && matches!(input, Input::Keys(_) | Input::Text(_)) {
            prop_assert_eq!(assessment.tier, Tier::Blocked, "{:?}", assessment);
        }
        let riskier = Target { app_allowed: false, security_settings: true, ..target };
        let raised = rules.assess(base, &riskier, &input);
        prop_assert!(raised.tier >= assessment.tier.max(Tier::Consequential), "{:?}", raised);
        for reason in &assessment.reasons {
            prop_assert!(raised.reasons.contains(reason), "{:?} kept", reason);
        }
    }
}
