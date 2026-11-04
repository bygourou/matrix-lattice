//! Registry of gallery pages. Each workstream lists its pages in its own
//! `pages/<ws>/mod.rs` (`all()`); [`all`] concatenates them.

use std::any::Any;
use std::fmt::{self, Debug};
use std::sync::Arc;

use crate::pages;

/// A message of a gallery page. `text` is the `{:?}` of the page's own message, so scripts
/// and logs can read it; the message itself travels in `payload` and comes back through
/// [`PageMsg::downcast`].
#[derive(Clone)]
pub struct PageMsg {
    pub text: String,
    payload: Arc<dyn Any + Send + Sync>,
}

impl PageMsg {
    /// Wraps a page's message.
    pub fn new<M: Any + Send + Sync + Debug>(message: M) -> Self {
        Self {
            text: format!("{message:?}"),
            payload: Arc::new(message),
        }
    }

    /// The page's message, if it is of type `M`.
    pub fn downcast<M: Any>(&self) -> Option<&M> {
        self.payload.downcast_ref::<M>()
    }
}

impl Debug for PageMsg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

/// A built page: a screen or widget rendered with one fixture.
pub trait PageView {
    /// Renders the page. Its messages are wrapped in [`PageMsg`].
    fn view(&self) -> iced::Element<'_, PageMsg>;

    /// Applies one of the page's messages to its state. Pages without state keep the
    /// default, which does nothing.
    fn update(&mut self, _msg: &PageMsg) {}

    /// Takes the lines the page logged since the last call (for example the commands it
    /// queued), so the caller can print them. Pages that log nothing keep the default.
    fn take_log(&mut self) -> Vec<String> {
        Vec::new()
    }
}

/// A gallery page, registered in its workstream's `pages/<ws>/mod.rs`.
#[derive(Clone, Copy)]
pub struct Page {
    /// Unique name, used by `--page` and printed in the page list.
    pub name: &'static str,
    /// Fixture states, e.g. "empty", "loading", "error", "long". The first is the default.
    pub fixtures: &'static [&'static str],
    /// Builds the page with the fixture of the given name.
    pub build: fn(fixture: &str) -> Box<dyn PageView>,
}

/// Every registered page, in display order.
pub fn all() -> Vec<Page> {
    [
        pages::reference::all(),
        pages::widgets::all(),
        pages::screens::all(),
        pages::call::all(),
        pages::extras::all(),
    ]
    .into_iter()
    .flatten()
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn page_names_are_unique() {
        let pages = all();
        let names: HashSet<&str> = pages.iter().map(|page| page.name).collect();
        assert_eq!(names.len(), pages.len());
    }

    #[test]
    fn page_msg_keeps_its_payload_and_debug_text() {
        #[derive(Debug, Clone, PartialEq)]
        enum Tick {
            Once,
        }
        let msg = PageMsg::new(Tick::Once);
        assert_eq!(msg.text, "Once");
        assert_eq!(msg.downcast::<Tick>(), Some(&Tick::Once));
        assert_eq!(msg.downcast::<String>(), None);
    }
}
