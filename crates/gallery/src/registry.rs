//! Registry of gallery pages. Each workstream lists its pages in its own
//! `pages/<ws>/mod.rs` (`all()`); [`all`] concatenates them.

use crate::pages;

/// A built page: a screen or widget rendered with one fixture.
pub trait PageView {
    /// Renders the page. Inner screen messages are mapped to their `{:?}` text,
    /// so scripts and logs can read them.
    fn view(&self) -> iced::Element<'_, String>;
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
}
