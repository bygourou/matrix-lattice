//! The shell's view: the offline bar over the panes, the banner cards floating over them, the
//! space bar, the splitters and the right panel. Colours, spacing and sizes come from the active
//! tokens ([`theme::active`]), read once per frame.

use crate::theme::fonts::text;
use core_api::MxcUri;
use iced::alignment::{Horizontal, Vertical};
use iced::widget::button as iced_button;
use iced::widget::{Space, column, container, mouse_area, opaque, row, stack};
use iced::{Background, Border, Color, Element, Length, Padding, mouse};

use super::MenuItem;
use super::{AccountsMenu, Banner, Message, Panes, Splitter, State};
use crate::model::{AccountSummary, AppRequest};
use crate::screens::extras::streamer;
use crate::screens::user_settings::Section as SettingsSection;
use crate::t;
use crate::theme::{self, Tokens, fonts};
use crate::widgets::accessible;
use crate::widgets::avatar::Avatar;
use crate::widgets::button;
use crate::widgets::icon::{self, Icon};
use crate::widgets::menu::{self, AccountAvatar, Dot, Item, Menu};
use crate::widgets::shadow::shadowed;
use crate::widgets::tooltip::{self, Position};

/// Width of the space bar column, in logical pixels (Element's space panel).
pub(super) const SPACE_BAR_WIDTH: f32 = 68.0;
/// Side of the own avatar that opens the user menu, in logical pixels.
const USER_MENU_AVATAR_SIZE: f32 = 32.0;
/// Width of the grab area of a splitter, in logical pixels.
pub(super) const SPLITTER_WIDTH: f32 = 4.0;
/// Side of the settings glyph (Element's quick settings button): with the button's padding it
/// makes a 40 px button, centred in the space bar like the avatars above it.
const SETTINGS_ICON_SIZE: f32 = 24.0;
/// Height of the offline bar, in logical pixels.
const OFFLINE_BAR_HEIGHT: f32 = 32.0;
/// Width of a toast card (banner or temporary notice), in logical pixels. It matches the toast
/// widget's width, so the two kinds stack with their right edges aligned.
const TOAST_WIDTH: f32 = 360.0;
/// Height of the room and thread headers, in logical pixels. The toast cards start under it, so
/// they never cover the room name, its buttons or the thread's close button.
const HEADER_HEIGHT: f32 = 64.0;
/// Gap from the window edges (right) and under the header (top), in logical pixels.
const TOAST_MARGIN: f32 = 16.0;
const TOAST_TOP: f32 = HEADER_HEIGHT + TOAST_MARGIN;
/// Side of the icon of a banner card, in logical pixels.
const TOAST_ICON_SIZE: f32 = 20.0;

/// The whole shell: the offline bar on top, then the space bar, the room list, the room and the
/// right panel when it is open, with a splitter between the resizable panes. The banner cards
/// float over the panes.
pub fn layout<'a, M: From<Message> + 'a>(state: &'a State, panes: Panes<'a, M>) -> Element<'a, M> {
    let tokens = theme::active();
    let Panes {
        user_menu,
        space_bar_slots,
        room_list,
        tabs,
        room,
        right_panel,
    } = panes;
    // The toasts stay under the header of the room, which the strip pushes down.
    let mut toast_top = TOAST_TOP;
    let room = match tabs {
        Some(tabs) => {
            if let Length::Fixed(height) = tabs.as_widget().size_hint().height {
                toast_top += height;
            }
            column([tabs, room])
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        }
        None => room,
    };

    let fit = state.fit_panes();
    let mut items: Vec<Element<'a, M>> = vec![
        space_bar(&tokens, user_menu, space_bar_slots),
        pane(&tokens, room_list).width(fit.room_list).into(),
        splitter(&tokens, Splitter::RoomList).map(M::from),
        pane(&tokens, room).width(Length::Fill).into(),
    ];
    // The right panel is drawn only where the window has room for it (see `State::right_panel_shown`).
    if let (Some(right_panel), Some(width)) = (right_panel, fit.right_panel) {
        items.push(splitter(&tokens, Splitter::RightPanel).map(M::from));
        items.push(pane(&tokens, right_panel).width(width).into());
    }

    let mut offline = false;
    let mut notices: Vec<Element<'a, M>> = Vec::new();
    for banner in state.banners() {
        match banner {
            Banner::Offline => offline = true,
            other => notices.push(banner_card(&tokens, other).map(M::from)),
        }
    }
    if !state.toasts.is_empty() {
        notices.push(state.toasts.view().map(M::from));
    }

    let body: Element<'a, M> = row(items).height(Length::Fill).into();
    // The overlay stacks banner cards first, then the temporary toasts, all at the top right
    // below the header, with their right edges aligned. The stack is always there whether or not
    // a notice is shown, so the base keeps its widget tree and scroll offsets.
    let layer: Element<'a, M> = if notices.is_empty() {
        Space::new().width(Length::Fill).height(Length::Fill).into()
    } else {
        container(
            column(notices)
                .spacing(tokens.space.x2)
                .align_x(Horizontal::Right),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Horizontal::Right)
        .align_y(Vertical::Top)
        .padding(Padding::ZERO.top(toast_top).right(TOAST_MARGIN))
        .into()
    };
    let body = stack([body, layer]).into();
    // The offline bar has its slot, empty or not: the panes keep their widget tree, and with it
    // their scroll offsets and the focus, when the connection drops and comes back.
    let bar: Element<'a, M> = if offline {
        offline_bar(&tokens).map(M::from)
    } else {
        Space::new().into()
    };
    column([bar, body]).height(Length::Fill).into()
}

/// A pane of the body: its content on the canvas colour, as the space bar is. A glass theme makes
/// that colour translucent, so the backdrop shows through every pane alike, not only the space bar.
fn pane<'a, M: 'a>(tokens: &Tokens, content: Element<'a, M>) -> iced::widget::Container<'a, M> {
    let canvas = tokens.colors.bg_canvas_default;
    container(content)
        .height(Length::Fill)
        .style(move |_| pane_style(canvas))
}

/// The style of a pane: its canvas colour as the background, with its alpha.
fn pane_style(canvas: Color) -> container::Style {
    container::Style {
        background: Some(canvas.into()),
        ..container::Style::default()
    }
}

/// The left column: the user menu at the top, then the slots of the space bar, then the settings
/// button at the bottom. The right panel toggle is in the room header.
fn space_bar<'a, M: From<Message> + 'a>(
    tokens: &Tokens,
    user_menu: Element<'a, M>,
    slots: Vec<Element<'a, M>>,
) -> Element<'a, M> {
    let mut items = vec![user_menu];
    items.extend(slots);
    items.push(Space::new().height(Length::Fill).into());
    items.push(
        icon::icon_button_labelled_at(
            Icon::Settings,
            SETTINGS_ICON_SIZE,
            Some(Message::OpenSettings),
            &t!("shell-settings"),
            Position::Right,
        )
        .map(M::from),
    );
    let background = tokens.colors.bg_canvas_default;
    let edge = tokens.colors.bg_subtle_primary;
    container(
        column(items)
            .spacing(tokens.space.x2)
            .padding(tokens.space.x2)
            .align_x(Horizontal::Center)
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .width(SPACE_BAR_WIDTH)
    .height(Length::Fill)
    .style(move |_| container::Style {
        background: Some(background.into()),
        border: Border {
            color: edge,
            width: 1.0,
            ..Border::default()
        },
        ..container::Style::default()
    })
    .into()
}

/// The user menu: the own avatar as its trigger, with `badges` drawn over it at the bottom right
/// (in order), then the dot of the background accounts; the menu of the account, its accounts, then
/// `extra_items` after a separator. Closing the menu (Escape, a press outside, a chosen item) is
/// sent by the menu itself.
pub(super) fn user_menu<'a, M: From<Message> + Clone + 'a>(
    open: bool,
    user_id: &str,
    name: Option<&str>,
    avatar: Option<&MxcUri>,
    accounts: AccountsMenu<'_>,
    extra_items: Vec<MenuItem>,
    mut badges: Vec<Element<'a, M>>,
) -> Element<'a, M> {
    let tokens = theme::active();
    let hovered = tokens.colors.bg_action_tertiary_hovered;
    let pressed = tokens.colors.bg_action_tertiary_selected;
    let radius = tokens.radius.full;
    // A background account with unread messages puts its dot on the trigger, after the others.
    if let Some(dot) = menu::dot_element(trigger_dot(accounts.list)) {
        badges.push(dot);
    }

    let avatar: Element<'a, M> = Avatar::new(user_id, name)
        .mxc(avatar)
        .size(USER_MENU_AVATAR_SIZE)
        .view();
    let face: Element<'a, M> = if badges.is_empty() {
        avatar
    } else {
        let layer = container(row(badges))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Horizontal::Right)
            .align_y(Vertical::Bottom);
        stack([avatar, layer.into()])
            .width(USER_MENU_AVATAR_SIZE)
            .height(USER_MENU_AVATAR_SIZE)
            .into()
    };
    let trigger = iced_button(face)
        .width(USER_MENU_AVATAR_SIZE)
        .height(USER_MENU_AVATAR_SIZE)
        .padding(0)
        .style(move |_: &iced::Theme, status| {
            let background = match status {
                iced_button::Status::Hovered => Some(Background::Color(hovered)),
                iced_button::Status::Pressed => Some(Background::Color(pressed)),
                iced_button::Status::Active | iced_button::Status::Disabled => None,
            };
            iced_button::Style {
                background,
                border: Border {
                    radius: radius.into(),
                    ..Border::default()
                },
                ..iced_button::Style::default()
            }
        });

    let label = t!("w11-user-menu");
    let items = user_menu_items(user_id, name, &accounts, extra_items)
        .into_iter()
        .map(|item| item.map(M::from))
        .collect();
    tooltip::tooltip(
        accessible::labelled(
            menu::menu_button(trigger, Menu::new(items).fit_window(), open, true, |open| {
                M::from(Message::UserMenu(open))
            }),
            &label,
        ),
        &label,
        Position::Right,
    )
}

/// The entries of the user menu: the name (or the user ID), the user ID under a name, the accounts
/// group (see [`accounts_items`]), the settings pages, then `extra_items` after a separator when
/// there are any, and last, after a separator, Sign out (destructive).
pub(super) fn user_menu_items(
    user_id: &str,
    name: Option<&str>,
    accounts: &AccountsMenu<'_>,
    extra_items: Vec<MenuItem>,
) -> Vec<MenuItem> {
    let mut items = vec![Item::Header(
        streamer::name(name.unwrap_or(user_id)).into_owned(),
    )];
    if name.is_some() {
        // Shown without an action: a single-line identifier, ellipsized when too long.
        items.push(Item::UserId(streamer::name(user_id).into_owned()));
    }
    items.extend(accounts_items(accounts));
    items.push(settings_item(
        t!("w11-user-menu-all-settings"),
        Icon::Settings,
        Message::OpenSettings,
    ));
    items.push(settings_item(
        t!("w11-user-menu-notifications"),
        Icon::Notifications,
        Message::OpenSettingsAt(SettingsSection::Notifications),
    ));
    items.push(settings_item(
        t!("w11-user-menu-security"),
        Icon::Shield,
        Message::OpenSettingsAt(SettingsSection::Security),
    ));
    items.push(settings_item(
        t!("w11-user-menu-feedback"),
        Icon::Help,
        Message::OpenFeedback,
    ));
    if !extra_items.is_empty() {
        items.push(Item::Separator);
        items.extend(extra_items);
    }
    items.push(Item::Separator);
    items.push(Item::Action {
        label: t!("w11-user-menu-sign-out"),
        icon: Some(Icon::SignOut),
        on_select: Some(Message::OpenSignOut),
        destructive: true,
    });
    items
}

/// The accounts group of the user menu: a heading, one row per account, then "Add account" when
/// another account can be added (disabled while the account shown is in a call or a live share),
/// then a separator. Nothing when there is no account to show and none to add.
fn accounts_items(accounts: &AccountsMenu<'_>) -> Vec<MenuItem> {
    if accounts.list.is_empty() && !accounts.can_add {
        return Vec::new();
    }
    let mut items = vec![Item::Header(t!("w14-accounts"))];
    items.extend(accounts.list.iter().map(account_item));
    if accounts.can_add {
        items.push(Item::Action {
            label: t!("w14-add-account"),
            icon: Some(Icon::Plus),
            on_select: (!accounts.blocked).then_some(Message::App(AppRequest::AddAccount)),
            destructive: false,
        });
    }
    items.push(Item::Separator);
    items
}

/// The row of `account`: its name (or its user ID) with the user ID under it, both hidden in
/// streamer mode. The account shown is checked. Another account is chosen when switching is
/// allowed; otherwise its row is disabled, with the hint why.
fn account_item(account: &AccountSummary) -> MenuItem {
    let id = account
        .user
        .as_ref()
        .map_or_else(String::new, ToString::to_string);
    let name = account.name.clone().filter(|name| !name.is_empty());
    let label = streamer::name(name.as_deref().unwrap_or(&id)).into_owned();
    let sub = if name.is_some() {
        streamer::name(&id).into_owned()
    } else {
        String::new()
    };
    let enabled = account.active || account.switch_allowed;
    Item::Account {
        avatar: AccountAvatar {
            user_id: id,
            name,
            mxc: account.avatar.clone(),
        },
        label,
        sub,
        dot: Dot::of(account.unread, account.highlight),
        checked: account.active,
        enabled,
        hint: (!enabled).then(|| t!("w14-switch-blocked")),
        on_select: enabled.then_some(Message::App(AppRequest::SwitchAccount(account.key))),
    }
}

/// The dot of the trigger: the unread messages of the background accounts, with a highlight when
/// one of them has one. The account shown is read in the room list, so it has no dot here.
fn trigger_dot(accounts: &[AccountSummary]) -> Dot {
    let background = || accounts.iter().filter(|account| !account.active);
    let unread = background().fold(0u32, |sum, account| sum.saturating_add(account.unread));
    let highlight = background().any(|account| account.highlight);
    Dot::of(unread, highlight)
}

/// A user menu entry that asks the shell for `message`.
fn settings_item(label: String, icon: Icon, message: Message) -> MenuItem {
    Item::Action {
        label,
        icon: Some(icon),
        on_select: Some(message),
        destructive: false,
    }
}

/// The bar between two panes. A press starts the drag; the cursor is then followed by the
/// state's drag subscription.
fn splitter<'a>(tokens: &Tokens, splitter: Splitter) -> Element<'a, Message> {
    let colour = tokens.colors.border_interactive_secondary;
    let bar = container(Space::new())
        .width(SPLITTER_WIDTH)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(colour.into()),
            ..container::Style::default()
        });
    mouse_area(bar)
        .on_press(Message::DragStart(splitter))
        .interaction(mouse::Interaction::ResizingHorizontally)
        .into()
}

/// The offline bar: a slim full-width bar over the panes, its text centred.
fn offline_bar<'a>(tokens: &Tokens) -> Element<'a, Message> {
    let colors = &tokens.colors;
    let glyph = colors.text_critical_primary;
    let background = colors.bg_critical_subtle;
    container(
        text(t!("shell-banner-offline"))
            .size(tokens.font.size_body_sm)
            .color(glyph),
    )
    .width(Length::Fill)
    .height(OFFLINE_BAR_HEIGHT)
    .align_x(Horizontal::Center)
    .align_y(Vertical::Center)
    .style(move |_| container::Style {
        background: Some(background.into()),
        ..container::Style::default()
    })
    .into()
}

/// A banner card, stacked with the temporary toasts at the top right below the header: a title
/// with its icon, the description when there is one, and the button, aligned right, when it has
/// an action. The card takes the clicks on itself; the layer around it stays transparent to the
/// panes.
fn banner_card<'a>(tokens: &Tokens, banner: Banner) -> Element<'a, Message> {
    let colors = &tokens.colors;
    let (glyph, title, description, action) = banner_text(banner);

    let heading = row![
        icon::icon(glyph, TOAST_ICON_SIZE, colors.icon_primary),
        text(title)
            .size(tokens.font.size_body_lg)
            .font(fonts::weight(tokens.font.weight_semibold))
            .color(colors.text_primary)
            .width(Length::Fill),
    ]
    .spacing(tokens.space.x3)
    .align_y(Vertical::Center);
    let mut items: Vec<Element<'a, Message>> = vec![heading.into()];
    if let Some(description) = description {
        items.push(
            text(description)
                .size(tokens.font.size_body_md)
                .color(colors.text_secondary)
                .width(Length::Fill)
                .into(),
        );
    }
    if let Some(action) = action {
        items.push(
            row![
                Space::new().width(Length::Fill),
                button::secondary(
                    &t!("w11-banner-later"),
                    Some(Message::DismissBanner(banner)),
                ),
                button::primary(&action, Some(Message::BannerAction(banner)),),
            ]
            .spacing(tokens.space.x2)
            .align_y(Vertical::Center)
            .into(),
        );
    }

    let canvas = tokens.opaque_canvas();
    let edge = colors.border_interactive_secondary;
    let shadow = tokens.shadow.floating;
    let radius = tokens.radius.md;
    let card = container(column(items).spacing(tokens.space.x2))
        .width(TOAST_WIDTH)
        .padding(tokens.space.x4)
        .style(move |_| container::Style {
            background: Some(canvas.into()),
            border: Border {
                color: edge,
                width: 1.0,
                radius: radius.into(),
            },
            ..container::Style::default()
        });
    let card = shadowed(card, shadow, radius);
    opaque(card)
}

/// The icon, title, description and button label of a banner. The offline bar is not a card:
/// its arm only keeps the match total.
fn banner_text(banner: Banner) -> (Icon, String, Option<String>, Option<String>) {
    match banner {
        Banner::Offline => (Icon::Warning, t!("shell-banner-offline"), None, None),
        Banner::VerifySession => (
            Icon::Shield,
            t!("shell-verify-device"),
            Some(t!("w11-banner-verify-description")),
            Some(t!("shell-banner-verify-action")),
        ),
        Banner::SetUpRecovery => (
            Icon::Shield,
            t!("shell-banner-set-up-backup"),
            Some(t!("w11-banner-set-up-description")),
            Some(t!("shell-banner-create-recovery-key")),
        ),
        Banner::EnterRecoveryKey => (
            Icon::Key,
            t!("w11-banner-enter-key-title"),
            Some(t!("shell-banner-enter-key-text")),
            Some(t!("shell-banner-enter-recovery-key")),
        ),
    }
}

#[cfg(test)]
mod tests {
    use core_api::UserId;

    use super::*;
    use crate::model::AccountKey;

    /// A translucent canvas (a glass theme's panel) stays translucent in a pane: the backdrop shows
    /// through the room list, the room and the right panel as through the space bar.
    #[test]
    fn a_pane_keeps_the_alpha_of_the_canvas() {
        let mut tokens = Tokens::light();
        tokens.colors.bg_canvas_default.a = 0.5;
        let canvas = tokens.colors.bg_canvas_default;
        let style = pane_style(canvas);
        match style.background {
            Some(Background::Color(color)) => assert_eq!(color, canvas),
            other => panic!("a pane is a colour, got {other:?}"),
        }
    }

    /// An opaque canvas (any theme but a glass one) gives an opaque pane, as before.
    #[test]
    fn a_pane_of_an_opaque_canvas_is_opaque() {
        let canvas = Tokens::light().colors.bg_canvas_default;
        assert!((canvas.a - 1.0).abs() < f32::EPSILON);
        assert!(matches!(
            pane_style(canvas).background,
            Some(Background::Color(color)) if (color.a - 1.0).abs() < f32::EPSILON
        ));
    }

    #[test]
    fn user_menu_hides_the_name_and_the_id_in_streamer_mode() {
        use crate::widgets::avatar::set_streamer_mode;
        set_streamer_mode(true);
        let items = user_menu_items(
            "@me:example.org",
            Some("Me"),
            &AccountsMenu::default(),
            Vec::new(),
        );
        set_streamer_mode(false);
        // The header, then the user ID line under the name; the settings follow.
        let labels: Vec<String> = match items.as_slice() {
            [Item::Header(name), Item::UserId(label), ..] => {
                vec![name.clone(), label.clone()]
            }
            _ => Vec::new(),
        };
        assert_eq!(
            labels,
            vec![streamer::MASK.to_owned(), streamer::MASK.to_owned()]
        );
    }

    /// An account of the switcher, for the tests of the menu.
    fn summary(
        key: u64,
        user: &str,
        name: &str,
        active: bool,
        switch_allowed: bool,
    ) -> AccountSummary {
        AccountSummary {
            key: AccountKey(key),
            user: Some(UserId::from(user.to_owned())),
            name: Some(name.to_owned()),
            avatar: None,
            unread: 0,
            highlight: false,
            active,
            switch_allowed,
        }
    }

    /// The account rows of a user menu, in order.
    fn account_rows(items: &[MenuItem]) -> Vec<&MenuItem> {
        items
            .iter()
            .filter(|item| matches!(item, Item::Account { .. }))
            .collect()
    }

    fn menu_for(list: &[AccountSummary], can_add: bool, blocked: bool) -> Vec<MenuItem> {
        let accounts = AccountsMenu {
            list,
            can_add,
            blocked,
        };
        user_menu_items("@me:example.org", Some("Me"), &accounts, Vec::new())
    }

    #[test]
    fn accounts_list_the_one_shown_checked_and_the_others_switchable() {
        let list = [
            summary(0, "@me:example.org", "Me", true, false),
            summary(1, "@bob:example.org", "Bob", false, true),
        ];
        let items = menu_for(&list, false, false);
        let rows = account_rows(&items);
        assert_eq!(rows.len(), 2);
        let checked: Vec<bool> = rows
            .iter()
            .map(|item| matches!(item, Item::Account { checked: true, .. }))
            .collect();
        assert_eq!(checked, vec![true, false]);
        assert!(matches!(
            rows[1],
            Item::Account {
                enabled: true,
                on_select: Some(Message::App(AppRequest::SwitchAccount(AccountKey(1)))),
                ..
            }
        ));
    }

    #[test]
    fn switch_is_disabled_with_the_hint_while_blocked() {
        let list = [
            summary(0, "@me:example.org", "Me", true, false),
            summary(1, "@bob:example.org", "Bob", false, false),
        ];
        let items = menu_for(&list, false, true);
        let bob = account_rows(&items)[1].clone();
        assert!(matches!(
            bob,
            Item::Account {
                enabled: false,
                on_select: None,
                hint: Some(hint),
                ..
            } if hint == "End the call or location sharing first"
        ));
    }

    #[test]
    fn streamer_mode_hides_the_account_names_and_ids() {
        use crate::widgets::avatar::set_streamer_mode;
        let list = [summary(1, "@bob:example.org", "Bob", false, true)];
        set_streamer_mode(true);
        let items = menu_for(&list, false, false);
        set_streamer_mode(false);
        assert!(matches!(
            account_rows(&items)[0],
            Item::Account { label, sub, .. } if label == streamer::MASK && sub == streamer::MASK
        ));
    }

    #[test]
    fn add_account_is_offered_only_when_it_can_be_added() {
        let is_add = |item: &MenuItem| {
            matches!(
                item,
                Item::Action {
                    on_select: Some(Message::App(AppRequest::AddAccount)),
                    ..
                }
            )
        };
        let list = [summary(0, "@me:example.org", "Me", true, false)];
        assert!(menu_for(&list, true, false).iter().any(is_add));
        assert!(!menu_for(&list, false, false).iter().any(is_add));
        // Blocked by a call: the item is there, drawn disabled.
        let blocked = menu_for(&list, true, true);
        assert!(blocked.iter().any(|item| matches!(
            item,
            Item::Action { label, on_select: None, .. } if label.as_str() == t!("w14-add-account")
        )));
        assert!(!blocked.iter().any(is_add));
    }

    #[test]
    fn trigger_dot_comes_from_the_background_accounts_only() {
        let mut shown = summary(0, "@me:example.org", "Me", true, false);
        shown.unread = 4;
        shown.highlight = true;
        let mut bob = summary(1, "@bob:example.org", "Bob", false, true);
        bob.unread = 2;
        assert_eq!(trigger_dot(&[shown.clone(), bob.clone()]), Dot::Unread);
        bob.highlight = true;
        assert_eq!(trigger_dot(&[shown.clone(), bob]), Dot::Highlight);
        assert_eq!(trigger_dot(&[shown]), Dot::None);
    }
}
