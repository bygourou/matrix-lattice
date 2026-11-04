//! Gallery page of the virtualised list (W5.4a). Read-only: the gallery has no page
//! update loop, so the list shows its first rows and reports its messages as text.

use iced::Element;
use iced::widget::{column, text};
use ui::widgets::virtual_list::{self, State};

use crate::fixtures::widgets::virtual_list::{Row, rows};
use crate::registry::{Page, PageView};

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
    fn view(&self) -> Element<'_, String> {
        virtual_list::virtual_list(&self.state, row_view, |message| format!("{message:?}"))
    }
}

/// One row: title and body.
fn row_view(row: &Row) -> Element<'_, String> {
    column![text(row.title.as_str()), text(row.body.as_str())].into()
}
