//! Gallery page of the tile actions: hover bar and context menu (W6, task 6.4c1). Placeholder
//! until the task fills it in.

use iced::Element;
use iced::widget::Space;

use crate::registry::{Page, PageMsg, PageView};

/// The page (placeholder: one empty fixture).
pub fn page() -> Page {
    Page {
        name: "room_actions",
        fixtures: &["default"],
        build,
    }
}

fn build(_fixture: &str) -> Box<dyn PageView> {
    Box::new(Placeholder)
}

/// Draws nothing until the task lands.
struct Placeholder;

impl PageView for Placeholder {
    fn view(&self) -> Element<'_, PageMsg> {
        Space::new().into()
    }
}
