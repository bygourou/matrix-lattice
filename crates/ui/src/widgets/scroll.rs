//! Vertical scroll areas whose scrollbar has its own gutter: the bar is embedded beside the
//! content, never drawn over it, so trailing buttons and text stay visible and clickable.
//! Use [`vertical`] instead of a bare `scrollable` for any scrolled column of content.

use iced::Element;
use iced::widget::scrollable::{self, Scrollable};

/// Width of the scrollbar and its scroller, in px (the same thin bar as the virtual list).
pub const BAR_WIDTH: f32 = 6.0;

/// The vertical scrollbar of every scroll area: thin, embedded with a gap before the content.
pub fn bar() -> scrollable::Scrollbar {
    let tokens = crate::theme::active();
    scrollable::Scrollbar::new()
        .width(BAR_WIDTH)
        .scroller_width(BAR_WIDTH)
        .spacing(tokens.space.x1)
}

/// A vertical scroll area around `content` with an embedded scrollbar ([`bar`]). The gutter is
/// only reserved while the content overflows.
pub fn vertical<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Scrollable<'a, M> {
    Scrollable::new(content).direction(scrollable::Direction::Vertical(bar()))
}
