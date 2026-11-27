use super::*;

#[test]
fn close_pushes_close_intent() {
    let mut state = panel(sample());

    let _ = state.update(Message::Close);

    match state.take_intents().as_slice() {
        [Intent::Close] => {}
        other => panic!("expected one Close, got {other:?}"),
    }
}

#[test]
fn summary_page_title_is_room_info() {
    let state = panel(sample());

    assert_eq!(state.page_title(), "Room info");
    assert!(!state.has_back());
}

#[test]
fn every_sub_page_has_back_to_the_summary() {
    for open in [
        Message::OpenPeople,
        Message::OpenPinned,
        Message::OpenThreads,
        Message::OpenFiles,
        Message::OpenNotifications,
        Message::OpenExtensions,
    ] {
        let mut state = panel(sample());
        let _ = state.update(open);
        assert!(state.has_back(), "{:?} has no back", state.page);

        let _ = state.update(Message::Back);
        assert_eq!(state.page, Page::Summary);
    }
}

#[test]
fn settings_row_emits_open_settings() {
    let mut state = panel(sample());

    let _ = state.update(Message::OpenSettings);

    match state.take_intents().as_slice() {
        [Intent::OpenSettings(room)] => assert_eq!(room, &RoomId::from("!a:lattice.test")),
        other => panic!("expected one OpenSettings, got {other:?}"),
    }
}

#[test]
fn share_room_row_emits_share_room() {
    let mut state = panel(sample());

    let _ = state.update(Message::ShareRoom);

    match state.take_intents().as_slice() {
        [Intent::ShareRoom(room)] => assert_eq!(room, &RoomId::from("!a:lattice.test")),
        other => panic!("expected one ShareRoom, got {other:?}"),
    }
}

#[test]
fn export_chat_row_emits_export_chat() {
    let mut state = panel(sample());

    let _ = state.update(Message::ExportChat);

    match state.take_intents().as_slice() {
        [Intent::ExportChat(room)] => assert_eq!(room, &RoomId::from("!a:lattice.test")),
        other => panic!("expected one ExportChat, got {other:?}"),
    }
}

#[test]
fn report_room_row_emits_report_room() {
    let mut state = panel(sample());

    let _ = state.update(Message::ReportRoom);

    match state.take_intents().as_slice() {
        [Intent::ReportRoom(room)] => assert_eq!(room, &RoomId::from("!a:lattice.test")),
        other => panic!("expected one ReportRoom, got {other:?}"),
    }
}

#[test]
fn report_user_emits_report_user() {
    let mut state = panel(sample());
    let carol = UserId::from("@carol:lattice.test");

    let _ = state.update(Message::ReportUser(carol.clone()));

    match state.take_intents().as_slice() {
        [Intent::ReportUser(user)] => assert_eq!(user, &carol),
        other => panic!("expected one ReportUser, got {other:?}"),
    }
}

#[test]
fn copy_link_row_emits_copy_room_link() {
    let mut state = panel(sample());

    let _ = state.update(Message::CopyLink);

    match state.take_intents().as_slice() {
        [Intent::CopyRoomLink(room)] => assert_eq!(room, &RoomId::from("!a:lattice.test")),
        other => panic!("expected one CopyRoomLink, got {other:?}"),
    }
}

#[test]
fn copy_user_id_emits_copy_user_id() {
    let mut state = panel(sample());
    let carol = UserId::from("@carol:lattice.test");

    let _ = state.update(Message::CopyUserId(carol.clone()));

    match state.take_intents().as_slice() {
        [Intent::CopyUserId(user)] => assert_eq!(user, &carol),
        other => panic!("expected one CopyUserId, got {other:?}"),
    }
}

#[test]
fn invite_pushes_intent() {
    let mut state = panel(sample());

    let _ = state.update(Message::Invite);

    match state.take_intents().as_slice() {
        [Intent::Invite(room)] => assert_eq!(room, &RoomId::from("!a:lattice.test")),
        other => panic!("expected one Invite, got {other:?}"),
    }
}
