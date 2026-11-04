//! Gallery page of the virtualised list (W5.4a). The list's own messages (scroll and row
//! measurements) are applied to its state, so a script's `scroll` step moves the rows.

use iced::Element;
use iced::widget::{column, text};
use ui::widgets::virtual_list::{self, State};

use crate::fixtures::widgets::virtual_list::{Row, rows};
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `short`, `long` and `empty`.
pub fn page() -> Page {
    Page {
        name: "virtual_list",
        fixtures: &["short", "long", "empty"],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    Box::new(VirtualListPage {
        state: State::new(rows(fixture)),
    })
}

/// The page: a virtual list over the fixture rows.
struct VirtualListPage {
    state: State<Row>,
}

impl PageView for VirtualListPage {
    fn view(&self) -> Element<'_, PageMsg> {
        virtual_list::virtual_list(&self.state, row_view, PageMsg::new)
    }

    fn update(&mut self, msg: &PageMsg) {
        if let Some(message) = msg.downcast::<virtual_list::Message>() {
            // The list's follow-up task (if any) is not run: the gallery has no runtime.
            let _ = self.state.update(message.clone());
        }
    }
}

/// One row: title and body.
fn row_view(row: &Row) -> Element<'_, PageMsg> {
    column![text(row.title.as_str()), text(row.body.as_str())].into()
}
