//! Gallery page of the Image editor mod.

use core_api::extras::{ModCmd, ImageEditorCmd, ImageEditorEvt, ImageEditorSettings};
use core_api::{Event, ExtrasCmd, FeatureId};
use ui::screens::extras::mods::{Page as ModPage, image_editor};

use super::fake_core::{FakeExtrasCore, refused};
use crate::registry::{Page, PageView};

/// The page, with fixtures `default`, `loading` (the core does not answer) and `error` (the core
/// refuses a change). Add the states of the mod: empty, long content, its dialog.
pub fn page() -> Page {
    Page {
        name: "extras_image_editor",
        fixtures: &["default", "loading", "error"],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut stored = ImageEditorSettings::default();
    let (answers, refuses) = (fixture != "loading", fixture == "error");
    let mut page = FakeExtrasCore::new([FeatureId::ImageEditor], move |command| {
        let ExtrasCmd::Mod(ModCmd::ImageEditor(command)) = command else {
            return None;
        };
        answers.then(|| answer(command, &mut stored, refuses))
    });
    page.open(ModPage::ImageEditor);
    if fixture == "error" {
        page.apply(image_editor::Message::ToggleExample(true));
    }
    Box::new(page)
}

/// Answers one command the way the core would.
fn answer(command: ImageEditorCmd, stored: &mut ImageEditorSettings, refuses: bool) -> Event {
    let request = match command {
        ImageEditorCmd::GetSettings { request } => request,
        ImageEditorCmd::SetSettings { request, .. } if refuses => return refused(request),
        ImageEditorCmd::SetSettings { request, settings } => {
            *stored = settings;
            request
        }
    };
    ImageEditorEvt::Settings {
        request: Some(request),
        settings: stored.clone(),
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness;

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript_capped(page.as_mut(), None, 0).expect("dump")
    }

    #[test]
    fn each_fixture_shows_its_state() {
        let (loading, failed) = ("Loading…", "Couldn't save the change");
        let default = dump("default");
        assert!(!default.contains(loading), "{default}");
        assert!(!default.contains(failed), "{default}");
        assert!(dump("loading").contains(loading));
        assert!(dump("error").contains(failed));
    }
}
