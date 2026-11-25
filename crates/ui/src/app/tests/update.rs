use super::*;

/// An app whose host has updates: the status starts Idle.
pub(super) fn update_app() -> App {
    let host = Host {
        updates_enabled: true,
        ..Host::default()
    };
    App::with_host(None, host)
}

pub(super) fn offer(version: &str) -> UpdateOffer {
    UpdateOffer {
        version: version.to_owned(),
        notes: None,
    }
}

#[test]
fn update_found_raises_one_toast_per_version() {
    let mut app = update_app();
    let before = app.next_toast_id;
    let found = |version: &str| Message::UpdateChecked {
        manual: false,
        result: Ok(Some(offer(version))),
    };
    let _ = app.update(found("2.0.0"));
    assert_eq!(app.next_toast_id, before + 1);
    let _ = app.update(found("2.0.0"));
    assert_eq!(app.next_toast_id, before + 1);
    let _ = app.update(found("2.0.1"));
    assert_eq!(app.next_toast_id, before + 2);
    assert_eq!(app.update, Some(UpdateStatus::Available(offer("2.0.1"))));
}

#[test]
fn automatic_check_failure_keeps_status() {
    let mut app = update_app();
    let _ = app.update(Message::UpdateChecked {
        manual: false,
        result: Err("offline".to_owned()),
    });
    assert_eq!(app.update, Some(UpdateStatus::Idle));
}

#[test]
fn manual_check_failure_shows_error() {
    let mut app = update_app();
    let _ = app.update(Message::UpdateChecked {
        manual: true,
        result: Err("offline".to_owned()),
    });
    assert_eq!(app.update, Some(UpdateStatus::Failed("offline".to_owned())));
}

#[test]
fn install_ignored_without_matching_offer() {
    let mut app = update_app();
    let _ = app.update(Message::UpdateChecked {
        manual: false,
        result: Ok(Some(offer("2.0.0"))),
    });
    let _ = app.update(Message::InstallUpdate("1.0.0".to_owned()));
    assert_eq!(app.update, Some(UpdateStatus::Available(offer("2.0.0"))));
}

#[test]
fn installed_update_saves_drafts_before_quitting() {
    let (mut app, mut endpoint) = app_in_thread();
    app.composer.set_text_unchecked("room draft");
    let _ = sent(&mut endpoint);
    app.set_update_status(Some(UpdateStatus::Installing));
    let _ = app.update(Message::UpdateInstalled(Ok(())));
    let commands = sent(&mut endpoint);
    assert!(saves_draft(&commands, "room draft", None), "{commands:?}");
}

#[test]
fn failed_install_shows_the_error() {
    let mut app = update_app();
    app.set_update_status(Some(UpdateStatus::Installing));
    let toasts = app.next_toast_id;
    let _ = app.update(Message::UpdateInstalled(Err("disk full".to_owned())));
    assert_eq!(
        app.update,
        Some(UpdateStatus::Failed("disk full".to_owned()))
    );
    // The error toast is one more toast pushed (the shell keeps its queue private).
    assert_eq!(app.next_toast_id, toasts + 1);
}

/// Starts an automatic check, which stays in flight: its answer is sent by the test.
pub(super) fn start_automatic_check(app: &mut App) {
    let _ = app.check_for_update(false);
    assert!(app.update_in_flight);
}

#[test]
fn check_ignored_while_installing() {
    let mut app = update_app();
    app.set_update_status(Some(UpdateStatus::Installing));
    let _ = app.update(Message::UpdateTick);
    assert!(!app.update_in_flight);
    assert_eq!(app.update, Some(UpdateStatus::Installing));
}

#[test]
fn manual_check_during_automatic_waits_for_it() {
    let mut app = update_app();
    start_automatic_check(&mut app);
    let _ = app.check_for_update(true);
    assert_eq!(app.update, Some(UpdateStatus::Checking));
    assert!(app.update_manual_pending);
    // Still one check in flight: the answer counts as manual.
    let _ = app.update(Message::UpdateChecked {
        manual: false,
        result: Ok(None),
    });
    assert_eq!(app.update, Some(UpdateStatus::UpToDate));
    assert!(!app.update_in_flight);
    assert!(!app.update_manual_pending);
}

#[test]
fn stale_answer_ignored_while_installing() {
    let mut app = update_app();
    app.set_update_status(Some(UpdateStatus::Installing));
    let _ = app.update(Message::UpdateChecked {
        manual: false,
        result: Ok(Some(offer("2.0.0"))),
    });
    assert_eq!(app.update, Some(UpdateStatus::Installing));
}

#[test]
fn second_install_ignored_while_installing() {
    let mut app = update_app();
    let _ = app.update(Message::UpdateChecked {
        manual: false,
        result: Ok(Some(offer("2.0.0"))),
    });
    let _ = app.update(Message::InstallUpdate("2.0.0".to_owned()));
    assert_eq!(app.update, Some(UpdateStatus::Installing));
    let toasts = app.next_toast_id;
    let _ = app.update(Message::InstallUpdate("2.0.0".to_owned()));
    assert_eq!(app.update, Some(UpdateStatus::Installing));
    assert_eq!(app.next_toast_id, toasts, "no notice for a second install");
}

#[test]
fn automatic_no_update_withdraws_offer() {
    let mut app = update_app();
    let _ = app.update(Message::UpdateChecked {
        manual: false,
        result: Ok(Some(offer("2.0.0"))),
    });
    let _ = app.update(Message::UpdateChecked {
        manual: false,
        result: Ok(None),
    });
    assert_eq!(app.update, Some(UpdateStatus::Idle));
    assert_eq!(app.update_offer, None);
}

#[test]
fn install_after_failed_check_uses_last_offer() {
    let mut app = update_app();
    let _ = app.update(Message::UpdateChecked {
        manual: false,
        result: Ok(Some(offer("2.0.0"))),
    });
    let _ = app.update(Message::UpdateChecked {
        manual: true,
        result: Err("offline".to_owned()),
    });
    assert_eq!(app.update, Some(UpdateStatus::Failed("offline".to_owned())));
    let _ = app.update(Message::InstallUpdate("2.0.0".to_owned()));
    assert_eq!(app.update, Some(UpdateStatus::Installing));
}

#[test]
fn install_without_offer_shows_notice() {
    let mut app = update_app();
    let toasts = app.next_toast_id;
    let _ = app.update(Message::InstallUpdate("2.0.0".to_owned()));
    assert_eq!(app.update, Some(UpdateStatus::Idle));
    assert_eq!(app.next_toast_id, toasts + 1);
}

#[test]
fn first_check_runs_once_on_shell() {
    let mut app = update_app();
    let _ = app.enter_shell();
    assert!(app.update_started);
    assert!(app.update_in_flight);
    // Leave the shell and come back: no second check is started by the entry.
    app.update_in_flight = false;
    app.screen = Screen::Auth;
    let _ = app.enter_shell();
    assert!(!app.update_in_flight);
}

#[test]
fn status_reaches_user_settings() {
    let mut app = update_app();
    let _ = app.update(Message::UpdateChecked {
        manual: false,
        result: Ok(Some(offer("2.0.0"))),
    });
    assert_eq!(
        app.user_settings.update_status(),
        Some(&UpdateStatus::Available(offer("2.0.0")))
    );
}
