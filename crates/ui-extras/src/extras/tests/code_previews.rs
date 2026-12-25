use super::*;

#[test]
fn code_previews_feature_opens_its_settings_page_and_reads_settings() {
    let mut state = loaded();
    state.on_event(&features(&[FeatureId::CodeLinkPreviews]));
    assert!(state.code_link_previews_on());
    assert!(state.settings_pages().contains(&SettingsPage::CodePreviews));
    assert!(matches!(
        state.take_outbox().as_slice(),
        [Command::Extras(ExtrasCmd::GetCodePreviewSettings { .. })]
    ));
}
