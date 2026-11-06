//! The shell's view: the banners over the panes, the space bar, the splitters and the right
//! panel. Colours, spacing and sizes come from the active tokens ([`theme::active`]), read
//! once per frame.

use iced::alignment::Vertical;
use iced::widget::{Space, column, container, mouse_area, row, text};
use iced::{Element, Length, mouse};

use super::{Banner, Message, Panes, Splitter, State};
use crate::app;
use crate::t;
use crate::theme::{self, Tokens};
use crate::widgets::button;
use crate::widgets::icon::{self, Icon};
use crate::widgets::tooltip::{self, Position};

/// Width of the space bar column, in logical pixels.
const SPACE_BAR_WIDTH: f32 = 72.0;
/// Width of the grab area of a splitter, in logical pixels.
const SPLITTER_WIDTH: f32 = 4.0;
/// Side of the glyphs of the space bar buttons, in logical pixels.
const ICON_SIZE: f32 = 20.0;

/// The whole shell: the banners on top, then the space bar, the room list, the room and the
/// right panel when it is open, with a splitter between the resizable panes.
pub fn layout<'a>(state: &'a State, panes: Panes<'a>) -> Element<'a, app::Message> {
    let tokens = theme::active();
    let Panes {
        space_bar_slots,
        room_list,
        room,
        right_panel,
    } = panes;

    let mut items: Vec<Element<'a, app::Message>> = vec![
        space_bar(&tokens, space_bar_slots),
        container(room_list)
            .width(state.room_list_width)
            .height(Length::Fill)
            .into(),
        splitter(&tokens, Splitter::RoomList),
        container(room)
            .width(Length::Fill)
            .height(Length::Fill)
            .into(),
    ];
    if let Some(right_panel) = right_panel {
        items.push(splitter(&tokens, Splitter::RightPanel));
        items.push(
            container(right_panel)
                .width(state.right_panel_width)
                .height(Length::Fill)
                .into(),
        );
    }

    let mut stack: Vec<Element<'a, app::Message>> = state
        .banners()
        .into_iter()
        .map(|banner| banner_row(&tokens, banner))
        .collect();
    stack.push(row(items).height(Length::Fill).into());
    column(stack).height(Length::Fill).into()
}

/// The left column: the slots of the space bar, then the right panel and settings buttons
/// at the bottom.
fn space_bar<'a>(
    tokens: &Tokens,
    slots: Vec<Element<'a, app::Message>>,
) -> Element<'a, app::Message> {
    let mut items = slots;
    items.push(Space::new().height(Length::Fill).into());
    items.push(tooltip::tooltip(
        icon::icon_button(Icon::Info, ICON_SIZE, Some(Message::ToggleRightPanel))
            .map(app::Message::Shell),
        &t!("shell-toggle-right-panel"),
        Position::Right,
    ));
    items.push(tooltip::tooltip(
        icon::icon_button(Icon::Settings, ICON_SIZE, Some(Message::OpenSettings))
            .map(app::Message::Shell),
        &t!("shell-settings"),
        Position::Right,
    ));
    let background = tokens.colors.bg_subtle_secondary;
    container(
        column(items)
            .spacing(tokens.space.x2)
            .padding(tokens.space.x2)
            .height(Length::Fill),
    )
    .width(SPACE_BAR_WIDTH)
    .height(Length::Fill)
    .style(move |_| container::Style {
        background: Some(background.into()),
        ..container::Style::default()
    })
    .into()
}

/// The bar between two panes. A press starts the drag; the cursor is then followed by the
/// state's drag subscription.
fn splitter<'a>(tokens: &Tokens, splitter: Splitter) -> Element<'a, app::Message> {
    let colour = tokens.colors.border_interactive_secondary;
    let bar = container(Space::new())
        .width(SPLITTER_WIDTH)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(colour.into()),
            ..container::Style::default()
        });
    mouse_area(bar)
        .on_press(app::Message::Shell(Message::DragStart(splitter)))
        .interaction(mouse::Interaction::ResizingHorizontally)
        .into()
}

/// One banner: its text, and the button when it has an action.
fn banner_row<'a>(tokens: &Tokens, banner: Banner) -> Element<'a, app::Message> {
    let colors = &tokens.colors;
    let (label, action) = banner_text(banner);
    let mut items: Vec<Element<'a, app::Message>> = vec![
        text(label)
            .size(tokens.font.size_body_md)
            .color(colors.text_primary)
            .width(Length::Fill)
            .into(),
    ];
    if let Some(action) = action {
        items.push(
            button::primary(
                &action,
                Some(app::Message::Shell(Message::BannerAction(banner))),
            )
            .into(),
        );
    }
    let background = match banner {
        Banner::Offline => colors.bg_critical_subtle,
        Banner::VerifySession | Banner::SetUpRecovery | Banner::EnterRecoveryKey => {
            colors.bg_info_subtle
        }
    };
    container(
        row(items)
            .spacing(tokens.space.x4)
            .align_y(Vertical::Center),
    )
    .width(Length::Fill)
    .padding([tokens.space.x2, tokens.space.x4])
    .style(move |_| container::Style {
        background: Some(background.into()),
        ..container::Style::default()
    })
    .into()
}

/// The text of a banner and the label of its button, if it has one.
fn banner_text(banner: Banner) -> (String, Option<String>) {
    match banner {
        Banner::Offline => (t!("shell-banner-offline"), None),
        Banner::VerifySession => (
            t!("shell-verify-device"),
            Some(t!("shell-banner-verify-action")),
        ),
        Banner::SetUpRecovery => (
            t!("shell-banner-set-up-backup"),
            Some(t!("shell-banner-create-recovery-key")),
        ),
        Banner::EnterRecoveryKey => (
            t!("shell-banner-enter-key-text"),
            Some(t!("shell-banner-enter-recovery-key")),
        ),
    }
}
