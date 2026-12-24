//! The auth views: restoring, the login form, the server picker, the browser wait, the re-auth
//! page, and the create-account and password-reset forms. Colours, spacing and sizes come from
//! the active tokens ([`theme::active`]), read once per frame.
//!
//! The screen is Element's auth page: a card centred on a gradient backdrop, with a brand
//! header on the left and the step on the right. Under [`NARROW_WIDTH`] the header goes and the
//! card fills the window.

use std::f32::consts::FRAC_PI_4;
use std::sync::Arc;

use crate::theme::fonts::text;
use core_api::ErrorKind;
use core_api::session::{
    Account, Password, QR_LOGIN_UNSUPPORTED, QR_LOGIN_WRONG_CHECK_CODE, RegisterRefusal,
    RegisterStage, ServerInfo, SsoProvider,
};
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{Clipboard, Shell, Widget, mouse, overlay, renderer};
use iced::alignment::{Horizontal, Vertical};
use iced::border::Radius;
use iced::gradient::Linear;
use iced::widget::text::Wrapping;
use iced::widget::{column, container, image, qr_code, responsive, row};
use iced::{
    Background, Border, Color, Element, Event, Length, Padding, Point, Rectangle, Size, Theme,
    Vector,
};

use super::forgot::{ForgotStage, forgot_offered};
use super::qr::QrStage;
use super::register::sign_up_offered;
use super::{Message, Method, Picker, State, Step, methods};
use crate::t;
use crate::theme::{self, Tokens, fonts};
use crate::widgets::accessible::labelled;
use crate::widgets::button;
use crate::widgets::checkbox::checkbox;
use crate::widgets::logo;
use crate::widgets::scroll;
use crate::widgets::shadow::shadowed;
use crate::widgets::spinner::spinner_static;
use crate::widgets::text_field::{TextField, text_field};

type Renderer = iced::Renderer;

/// Width of the card header column (px).
const HEADER_WIDTH: f32 = 206.0;
/// Width of the card body column (px), its padding included.
const BODY_WIDTH: f32 = 500.0;
/// Padding of the card header (px, all sides).
const HEADER_PADDING: f32 = 25.0;
/// Padding of the card body (px): top and bottom, then left and right.
const BODY_PADDING: [f32; 2] = [25.0, 60.0];
/// Below this window width (px) the header is hidden and the card fills the window: the
/// whole card and the 16 px page padding on each side no longer fit (Element hides the
/// header under 480 px, but its card shrinks; ours has fixed widths).
const NARROW_WIDTH: f32 = HEADER_WIDTH + BODY_WIDTH + 32.0;
/// Below this window height (px) the card starts higher up.
const SHORT_HEIGHT: f32 = 768.0;
/// Space above the card (px): 100 in a tall window, 50 in a short one.
const TOP_TALL: f32 = 100.0;
const TOP_SHORT: f32 = 50.0;
/// Size of one module of the QR code of the QR sign-in (px).
const QR_CELL_SIZE: f32 = 4.0;

/// Renders the screen. The layout depends on the window size, so it is built in
/// [`responsive`].
pub fn view(state: &State) -> Element<'_, Message> {
    responsive(move |size| page(state, size)).into()
}

/// The whole screen at `size`: the gradient backdrop, the card, the footer under it. The
/// backdrop scrolls when the window is shorter than the content.
fn page(state: &State, size: Size) -> Element<'_, Message> {
    let tokens: Arc<Tokens> = theme::active();
    let narrow = size.width < NARROW_WIDTH;
    let top = if size.height < SHORT_HEIGHT {
        TOP_SHORT
    } else {
        TOP_TALL
    };
    let footer = container(
        text(t!("w11-auth-footer-powered-by-matrix"))
            .size(tokens.font.size_body_xs)
            .color(tokens.colors.text_secondary),
    )
    .width(Length::Fill)
    .align_x(Horizontal::Center);
    let content = column![card(state, &tokens, narrow), footer]
        .spacing(tokens.space.x4)
        .align_x(Horizontal::Center);
    let centred = container(content)
        .padding(Padding {
            top,
            right: tokens.space.x4,
            bottom: tokens.space.x4,
            left: tokens.space.x4,
        })
        .width(Length::Fill)
        .align_x(Horizontal::Center);
    let backdrop = Linear::new(FRAC_PI_4 * 3.0)
        .add_stop(0.0, tokens.colors.bg_accent_subtle)
        .add_stop(1.0, tokens.colors.bg_info_subtle);
    container(
        scroll::vertical(centred)
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(move |_| container::Style {
        background: Some(Background::from(backdrop)),
        ..container::Style::default()
    })
    .into()
}

/// The card: the brand header (left) and the step (right), on the surface colour, with a soft
/// shadow. Narrow, it is the step alone, with all its corners rounded.
fn card<'a>(state: &'a State, tokens: &Tokens, narrow: bool) -> Element<'a, Message> {
    let colors = &tokens.colors;
    let radius = tokens.space.x6;
    let surface = colors.bg_subtle_secondary;
    let canvas = colors.bg_canvas_default;
    let shadow = tokens.shadow.floating;
    let body = container(step_body(state, tokens))
        .width(if narrow {
            Length::Fill
        } else {
            Length::Fixed(BODY_WIDTH)
        })
        .padding(Padding::from(BODY_PADDING))
        .align_y(Vertical::Center)
        .style(move |_| container::Style {
            background: Some(canvas.into()),
            border: Border {
                radius: if narrow {
                    Radius::from(radius)
                } else {
                    Radius::default().right(radius)
                },
                ..Border::default()
            },
            ..container::Style::default()
        });
    let inner: Element<'a, Message> = if narrow {
        body.into()
    } else {
        Element::new(StretchRow {
            children: vec![header(tokens), body.into()],
        })
    };
    let surface_box = container(inner)
        .width(if narrow { Length::Fill } else { Length::Shrink })
        .style(move |_| container::Style {
            background: Some(surface.into()),
            border: Border {
                radius: radius.into(),
                ..Border::default()
            },
            ..container::Style::default()
        });
    shadowed(surface_box, shadow, radius)
}

/// A row whose children are all as tall as the tallest one. The auth card uses it so the
/// step panel fills the card's height beside the brand header, even when the step is short
/// (restoring, connecting) and its content is centred vertically.
struct StretchRow<'a> {
    children: Vec<Element<'a, Message>>,
}

impl<'a> StretchRow<'a> {
    /// The tallest child at its intrinsic size, before the row height is known.
    fn measure(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> f32 {
        let child_limits = limits.loose();
        let mut height = 0.0f32;
        for (child, tree) in self.children.iter_mut().zip(tree.children.iter_mut()) {
            let node = child.as_widget_mut().layout(tree, renderer, &child_limits);
            height = height.max(node.size().height);
        }
        height
    }
}

impl Widget<Message, Theme, Renderer> for StretchRow<'_> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Shrink, Length::Shrink)
    }

    fn children(&self) -> Vec<Tree> {
        self.children.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.children);
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let height = self.measure(tree, renderer, limits);
        let child_limits = limits.loose().min_height(height);
        let mut children = Vec::with_capacity(self.children.len());
        let mut x = 0.0f32;
        for (child, tree) in self.children.iter_mut().zip(tree.children.iter_mut()) {
            let mut node = child.as_widget_mut().layout(tree, renderer, &child_limits);
            let size = node.size();
            node.move_to_mut(Point::new(x, 0.0));
            x += size.width;
            children.push(node);
        }
        let size = limits.resolve(Length::Shrink, Length::Shrink, Size::new(x, height));
        layout::Node::with_children(size, children)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        for ((child, tree), layout) in self
            .children
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
        {
            child
                .as_widget()
                .draw(tree, renderer, theme, style, layout, cursor, viewport);
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        for ((child, tree), layout) in self
            .children
            .iter_mut()
            .zip(tree.children.iter_mut())
            .zip(layout.children())
        {
            child
                .as_widget_mut()
                .operate(tree, layout, renderer, operation);
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        for ((child, tree), layout) in self
            .children
            .iter_mut()
            .zip(tree.children.iter_mut())
            .zip(layout.children())
        {
            child.as_widget_mut().update(
                tree, event, layout, cursor, renderer, clipboard, shell, viewport,
            );
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.children
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .map(|((child, tree), layout)| {
                child
                    .as_widget()
                    .mouse_interaction(tree, layout, cursor, viewport, renderer)
            })
            .max()
            .unwrap_or_default()
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        overlay::from_children(
            &mut self.children,
            tree,
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

/// The card header: the logo, then the app name.
fn header<'a>(tokens: &Tokens) -> Element<'a, Message> {
    container(
        column![
            image(logo::handle()).width(Length::Fill),
            text(brand::APP_NAME)
                .size(tokens.font.size_heading_sm)
                .font(fonts::weight(tokens.font.weight_semibold))
                .color(tokens.colors.text_primary),
        ]
        .spacing(tokens.space.x4),
    )
    .width(Length::Fixed(HEADER_WIDTH))
    .padding(HEADER_PADDING)
    .into()
}

/// The content of the current step, as the card body shows it.
fn step_body<'a>(state: &'a State, tokens: &Tokens) -> Element<'a, Message> {
    let body: Element<'a, Message> = match &state.step {
        Step::Restoring => restoring(tokens),
        Step::Login => match &state.picker {
            Some(picker) => picker_view(picker, tokens),
            None => login(state, tokens),
        },
        Step::Connecting => connecting(tokens),
        Step::Browser { url } => browser(url.as_deref(), tokens),
        Step::SoftLogout { account, oidc } => soft_logout(state, account, *oidc, tokens),
        Step::Register => register_form(state, tokens),
        Step::RegisterStage(stage) => stage_view(state, stage, tokens),
        Step::Forgot(stage) => forgot_view(state, stage, tokens),
        Step::Qr(stage) => qr_view(state, stage, tokens),
    };
    container(body).width(Length::Fill).into()
}

/// A heading of the step (the page title), in the primary colour, semibold, with 8 px above
/// it.
fn heading<'a>(tokens: &Tokens, content: String) -> Element<'a, Message> {
    container(
        text(content)
            .size(tokens.font.size_heading_md)
            .font(fonts::weight(tokens.font.weight_semibold))
            .color(tokens.colors.text_primary),
    )
    .padding(Padding {
        top: tokens.space.x2,
        right: 0.0,
        bottom: 0.0,
        left: 0.0,
    })
    .into()
}

/// One line of text in `color`, at the body size.
fn line<'a>(tokens: &Tokens, color: Color, content: impl Into<String>) -> Element<'a, Message> {
    text(content.into())
        .size(tokens.font.size_root)
        .color(color)
        .into()
}

/// The spinner with the "checking the server" text, while a check runs.
fn checking<'a>(tokens: &Tokens) -> Element<'a, Message> {
    row![
        spinner_static(tokens.space.x4),
        line(tokens, tokens.colors.text_secondary, t!("auth-checking")),
    ]
    .spacing(tokens.space.x2)
    .into()
}

/// The password field of the login and re-auth forms; Enter submits.
fn password_field<'a>(password: &str) -> TextField<'a, Message> {
    let label = t!("auth-password");
    text_field(Some(label.as_str()), password, "", |text| {
        Message::PasswordChanged(Password(text))
    })
    .secure()
    .on_submit(Message::Submit)
}

/// The form an error is shown on. It picks the wording of a wrong credential: the login form
/// names the username and password, the re-auth page the password, and the create-account and
/// reset forms say something went wrong.
#[derive(Clone, Copy)]
enum Form {
    Login,
    Reauth,
    Account,
}

/// The error of a failed attempt on `form`.
fn error_text(kind: &ErrorKind, form: Form) -> String {
    match (kind, form) {
        (ErrorKind::Auth, Form::Reauth) => t!("auth-error-password"),
        (ErrorKind::Auth, Form::Login) => t!("auth-error-credentials"),
        (ErrorKind::Network, _) => t!("auth-error-network"),
        (ErrorKind::RateLimited { .. }, _) => t!("auth-error-rate-limit"),
        (ErrorKind::AccountOpen, _) => t!("auth-error-account-open"),
        (ErrorKind::Other(message), _) if message.as_str() == QR_LOGIN_UNSUPPORTED => {
            t!("w11-auth-qr-unsupported")
        }
        (ErrorKind::Other(message), _) if message.as_str() == QR_LOGIN_WRONG_CHECK_CODE => {
            t!("w11-auth-qr-wrong-code")
        }
        _ => t!("auth-error-other"),
    }
}

/// The error line of `kind` on `form`, selectable with a Copy button; nothing when there is no error.
fn error_line<'a>(error: Option<&ErrorKind>, form: Form) -> Option<Element<'a, Message>> {
    error.map(|kind| crate::widgets::error_text::error_text(error_text(kind, form)))
}

/// The page while the saved session is looked up.
fn restoring<'a>(tokens: &Tokens) -> Element<'a, Message> {
    column![
        spinner_static(tokens.space.x4),
        line(tokens, tokens.colors.text_secondary, t!("auth-restoring")),
    ]
    .spacing(tokens.space.x4)
    .into()
}

/// The login form: the homeserver with Edit, then the methods the server offers.
fn login<'a>(state: &'a State, tokens: &Tokens) -> Element<'a, Message> {
    let colors = &tokens.colors;
    let busy = state.pending.is_some();
    let homeserver = state
        .info
        .as_ref()
        .map(|info| info.homeserver_url.clone())
        .unwrap_or_default();
    let edit: Element<'a, Message> =
        button::link(&t!("auth-edit"), (!busy).then_some(Message::OpenPicker)).into();
    let title = if state.adding {
        t!("w14-add-account-title")
    } else {
        t!("auth-title")
    };
    let mut items: Vec<Element<'a, Message>> = vec![
        heading(tokens, title),
        row![
            column![
                text(t!("auth-homeserver"))
                    .size(tokens.font.size_body_sm)
                    .color(colors.text_secondary),
                line(tokens, colors.text_primary, homeserver),
            ]
            .spacing(tokens.space.x1)
            .width(Length::Fill),
            edit,
        ]
        .spacing(tokens.space.x4)
        .into(),
    ];
    // The server ended the session: say why the form shows, right under the title.
    if state.signed_out {
        items.insert(
            1,
            line(tokens, colors.text_primary, t!("w11-auth-signed-out")),
        );
    }
    match &state.info {
        Some(info) => items.extend(methods_view(state, info, tokens)),
        None if busy => items.push(checking(tokens)),
        None => {}
    }
    items.extend(error_line(state.error.as_ref(), Form::Login));
    // An add is cancelled from its login form: the shown account comes back (see `Outcome::CancelAdd`).
    if state.adding {
        items.push(button::secondary(&t!("auth-cancel"), Some(Message::CancelAdd)).into());
    }
    column(items).spacing(tokens.space.x4).into()
}

/// The controls of the methods `info` offers: OIDC alone, or the password form and the SSO
/// buttons.
fn methods_view<'a>(
    state: &'a State,
    info: &ServerInfo,
    tokens: &Tokens,
) -> Vec<Element<'a, Message>> {
    let busy = state.pending.is_some();
    let offered = methods(info);
    if offered.is_empty() {
        return vec![line(
            tokens,
            tokens.colors.text_secondary,
            t!("auth-no-flows"),
        )];
    }
    if offered.contains(&Method::Oidc) {
        let continue_button = button::wide(
            button::Kind::Primary,
            &t!("auth-continue"),
            (!busy).then_some(Message::Oidc),
            button::Size::Medium,
        );
        let mut buttons: Vec<Element<'a, Message>> = vec![continue_button.into()];
        // The provider's page offers the sign-up too: it goes through the same browser login,
        // which opens that page first.
        if sign_up_offered(info) {
            let create: Element<'a, Message> = button::wide(
                button::Kind::Secondary,
                &t!("w11-auth-create-account"),
                (!busy).then_some(Message::OidcSignUp),
                button::Size::Medium,
            )
            .into();
            buttons.push(create);
        }
        // QR sign-in needs the device authorization grant (MSC4108): a provider without
        // it cannot complete the flow, so the button hides instead of failing.
        if info.capabilities.qr_login {
            buttons.push(
                button::wide(
                    button::Kind::Secondary,
                    &t!("w11-auth-sign-in-qr"),
                    (!busy).then_some(Message::QrLogin),
                    button::Size::Medium,
                )
                .into(),
            );
        }
        return buttons;
    }
    let mut items: Vec<Element<'a, Message>> = Vec::new();
    if offered.contains(&Method::Password) {
        let username_label = t!("auth-username");
        let username = text_field(
            Some(username_label.as_str()),
            &state.username,
            "",
            Message::UsernameChanged,
        )
        .on_submit(Message::Submit);
        let password = password_field(&state.password);
        let ready = !busy && !state.username.trim().is_empty() && !state.password.trim().is_empty();
        items.push(username.into());
        items.push(password.into());
        items.push(
            button::wide(
                button::Kind::Primary,
                &t!("auth-sign-in"),
                ready.then_some(Message::Submit),
                button::Size::Medium,
            )
            .into(),
        );
        if !ready {
            items.extend(
                sign_in_hint(&state.username, &state.password)
                    .map(|hint| line(tokens, tokens.colors.text_secondary, hint)),
            );
        }
        if forgot_offered(info) {
            items.push(
                button::link(
                    &t!("w11-auth-forgot-password"),
                    (!busy).then_some(Message::OpenForgot),
                )
                .into(),
            );
        }
        if sign_up_offered(info) {
            items.push(
                button::link(
                    &t!("w11-auth-create-account"),
                    (!busy).then_some(Message::OpenRegister),
                )
                .into(),
            );
        }
    }
    for method in offered {
        if let Method::Sso(provider) = method {
            let (label, provider_id) = match provider {
                Some(provider) => (continue_with(&provider), Some(provider.id)),
                None => (t!("auth-sso-button"), None),
            };
            items.push(sso_button(
                &label,
                (!busy).then_some(Message::Sso(provider_id)),
            ));
        }
    }
    items
}

/// What the sign-in form still needs, as text, while its button is disabled. `None` when both
/// the username and the password are filled.
fn sign_in_hint(username: &str, password: &str) -> Option<String> {
    match (username.trim().is_empty(), password.trim().is_empty()) {
        (true, true) => Some(t!("w11-auth-sign-in-hint-both")),
        (true, false) => Some(t!("w11-auth-sign-in-hint-username")),
        (false, true) => Some(t!("w11-auth-sign-in-hint-password")),
        (false, false) => None,
    }
}

/// The button of an SSO provider: as wide as the card, its label centred and wrapped inside it.
/// The button grows in height for a long label, so no line is cut.
fn sso_button<'a>(label: &str, on_press: Option<Message>) -> Element<'a, Message> {
    let tokens = theme::active();
    let label = text(label.to_owned())
        .size(tokens.font.size_body_md)
        .wrapping(Wrapping::Word)
        .align_x(Horizontal::Center)
        .width(Length::Fill);
    button::sized_content(
        button::Kind::Secondary,
        label,
        on_press,
        button::Size::Medium,
    )
    .width(Length::Fill)
    .height(Length::Shrink)
    .padding([tokens.space.x2, tokens.space.x4])
    .into()
}

/// The label of the button of an SSO `provider`: "Continue with GitHub".
fn continue_with(provider: &SsoProvider) -> String {
    t!("auth-continue-with", name = provider.name.as_str())
}

/// The server picker over the login form: a server name, Cancel and Continue.
fn picker_view<'a>(picker: &'a Picker, tokens: &Tokens) -> Element<'a, Message> {
    let busy = picker.request.is_some();
    let blank = picker.server.trim().is_empty();
    let label = t!("auth-picker-label");
    let field = text_field(
        Some(label.as_str()),
        &picker.server,
        "",
        Message::PickerChanged,
    )
    .on_submit(Message::PickerSubmit);
    let actions = row![
        button::secondary(&t!("auth-cancel"), Some(Message::PickerCancel)),
        button::primary(
            // The button itself says the check runs.
            &if busy {
                t!("rel-res-connecting")
            } else {
                t!("auth-continue")
            },
            (!busy && !blank).then_some(Message::PickerSubmit),
        ),
    ]
    .spacing(tokens.space.x4);
    let mut items: Vec<Element<'a, Message>> = vec![
        heading(tokens, t!("auth-picker-title")),
        line(tokens, tokens.colors.text_secondary, t!("auth-picker-hint")),
        field.width(Length::Fill).into(),
    ];
    if busy {
        items.push(checking(tokens));
    }
    if picker.invalid {
        items.push(crate::widgets::error_text::error_text(t!(
            "auth-picker-invalid"
        )));
    }
    items.extend(error_line(picker.error.as_ref(), Form::Login));
    items.push(actions.into());
    column(items).spacing(tokens.space.x4).into()
}

/// The page between Continue and the browser wait: "Connecting…" with a spinner, and Cancel.
fn connecting<'a>(tokens: &Tokens) -> Element<'a, Message> {
    column![
        heading(tokens, t!("auth-title")),
        row![
            spinner_static(tokens.space.x4),
            line(
                tokens,
                tokens.colors.text_secondary,
                t!("rel-res-connecting")
            ),
        ]
        .spacing(tokens.space.x2),
        button::tertiary(&t!("auth-cancel"), Some(Message::CancelBrowser)),
    ]
    .spacing(tokens.space.x4)
    .into()
}

/// The browser wait, or, when the browser did not open, the URL to copy by hand. Cancel
/// stops the login either way.
fn browser<'a>(url: Option<&str>, tokens: &Tokens) -> Element<'a, Message> {
    let mut items: Vec<Element<'a, Message>> = match url {
        None => vec![
            heading(tokens, t!("auth-browser-title")),
            line(
                tokens,
                tokens.colors.text_secondary,
                t!("auth-browser-body"),
            ),
            spinner_static(tokens.space.x4),
        ],
        Some(url) => vec![
            heading(tokens, t!("auth-browser-failed-title")),
            line(
                tokens,
                tokens.colors.text_secondary,
                t!("auth-browser-failed-body"),
            ),
            line(tokens, tokens.colors.text_primary, url.to_owned()),
            button::wide(
                button::Kind::Secondary,
                &t!("auth-copy-link"),
                Some(Message::CopyUrl),
                button::Size::Medium,
            )
            .into(),
        ],
    };
    items.push(button::tertiary(&t!("auth-cancel"), Some(Message::CancelBrowser)).into());
    column(items).spacing(tokens.space.x4).into()
}

/// The re-auth page after a soft logout: the account, the password, Sign in.
fn soft_logout<'a>(
    state: &'a State,
    account: &Account,
    oidc: bool,
    tokens: &Tokens,
) -> Element<'a, Message> {
    let busy = state.pending.is_some();
    // An account that signs in through the browser has no password to ask for: the button opens
    // the provider's page.
    let ready = !busy && (oidc || !state.password.trim().is_empty());
    let intro = if oidc {
        t!("w11-auth-soft-logout-intro-sso")
    } else {
        t!("auth-soft-logout-intro")
    };
    let mut items: Vec<Element<'a, Message>> = vec![
        heading(tokens, t!("auth-soft-logout-title")),
        line(tokens, tokens.colors.text_secondary, intro),
        line(
            tokens,
            tokens.colors.text_primary,
            t!("auth-signed-in-as", user = account.user_id.as_str()),
        ),
    ];
    if !oidc {
        items.push(password_field(&state.password).width(Length::Fill).into());
    }
    items.extend(error_line(state.error.as_ref(), Form::Reauth));
    items.push(
        button::wide(
            button::Kind::Primary,
            &t!("auth-sign-in"),
            ready.then_some(Message::Submit),
            button::Size::Medium,
        )
        .into(),
    );
    column(items).spacing(tokens.space.x4).into()
}

/// The QR sign-in: the code for the other device to scan, the check code it shows, the
/// confirmation code, then the set-up. Cancel stops the login at every step.
fn qr_view<'a>(state: &'a State, stage: &'a QrStage, tokens: &Tokens) -> Element<'a, Message> {
    let secondary = tokens.colors.text_secondary;
    let mut items: Vec<Element<'a, Message>> = match stage {
        QrStage::Starting => vec![
            heading(tokens, t!("w11-auth-sign-in-qr")),
            spinner_line(tokens, t!("w11-auth-qr-starting")),
        ],
        QrStage::Ready => vec![
            heading(tokens, t!("w11-auth-sign-in-qr")),
            line(tokens, secondary, t!("w11-auth-qr-instructions")),
            qr_image(state.qr.as_ref(), tokens),
            line(tokens, secondary, t!("w11-auth-qr-follow")),
        ],
        QrStage::Scanned => {
            let label = t!("w11-auth-qr-check-label");
            let ready = state.check_code.len() == 2;
            let field = text_field(
                Some(label.as_str()),
                &state.check_code,
                "",
                Message::CheckCodeChanged,
            )
            .on_submit(Message::Submit);
            vec![
                heading(tokens, t!("w11-auth-qr-check-title")),
                line(tokens, secondary, t!("w11-auth-qr-check-explainer")),
                field.width(Length::Fill).into(),
                button::wide(
                    button::Kind::Primary,
                    &t!("auth-continue"),
                    ready.then_some(Message::Submit),
                    button::Size::Medium,
                )
                .into(),
            ]
        }
        QrStage::Checking => vec![
            heading(tokens, t!("w11-auth-qr-check-title")),
            line(tokens, secondary, t!("w11-auth-qr-check-explainer")),
            working(tokens),
        ],
        QrStage::Cancelling => vec![heading(tokens, t!("w11-auth-sign-in-qr")), working(tokens)],
        QrStage::Approval { user_code } => vec![
            heading(tokens, t!("w11-auth-qr-approval-title")),
            line(tokens, secondary, t!("w11-auth-qr-approval-body")),
            text(user_code.clone())
                .size(tokens.font.size_heading_sm)
                .font(fonts::weight(tokens.font.weight_semibold))
                .color(tokens.colors.text_primary)
                .into(),
            spinner_line(tokens, t!("w11-auth-qr-waiting")),
        ],
        QrStage::Syncing => vec![
            heading(tokens, t!("w11-auth-sign-in-qr")),
            spinner_line(tokens, t!("w11-auth-qr-syncing")),
        ],
    };
    let cancel = (*stage != QrStage::Cancelling).then_some(Message::CancelBrowser);
    items.push(button::tertiary(&t!("auth-cancel"), cancel).into());
    column(items).spacing(tokens.space.x4).into()
}

/// The QR code to scan, centred, dark modules on a light ground whichever way the theme runs.
/// Nothing when there is no code yet.
fn qr_image<'a>(data: Option<&'a qr_code::Data>, tokens: &Tokens) -> Element<'a, Message> {
    let Some(data) = data else {
        return column![].into();
    };
    let ink = tokens.colors.text_primary;
    let paper = tokens.colors.bg_canvas_default;
    let (cell, background) = if brightness(ink) < brightness(paper) {
        (ink, paper)
    } else {
        (paper, ink)
    };
    let code = qr_code(data)
        .cell_size(QR_CELL_SIZE)
        .style(move |_: &iced::Theme| qr_code::Style { cell, background });
    container(labelled(code, &t!("w11-auth-qr-code-label")))
        .width(Length::Fill)
        .center_x(Length::Fill)
        .into()
}

/// The sum of the channels of a colour: a rough measure of how light it is.
fn brightness(color: Color) -> f32 {
    color.r + color.g + color.b
}

/// A spinner with a line of text beside it, while a step of the QR sign-in runs.
fn spinner_line<'a>(tokens: &Tokens, content: String) -> Element<'a, Message> {
    row![
        spinner_static(tokens.space.x4),
        line(tokens, tokens.colors.text_secondary, content),
    ]
    .spacing(tokens.space.x2)
    .into()
}

/// The text of a refusal of a registration or a password reset.
fn refusal_text(reason: &RegisterRefusal) -> String {
    match reason {
        RegisterRefusal::UserInUse => t!("w11-auth-refused-user-in-use"),
        RegisterRefusal::InvalidUsername => t!("w11-auth-refused-invalid-username"),
        RegisterRefusal::WeakPassword => t!("w11-auth-refused-weak-password"),
        RegisterRefusal::Exclusive => t!("w11-auth-refused-exclusive"),
        RegisterRefusal::Disabled => t!("w11-auth-refused-disabled"),
        RegisterRefusal::EmailInUse => t!("w11-auth-refused-email-in-use"),
        RegisterRefusal::EmailNotFound => t!("w11-auth-refused-email-not-found"),
        RegisterRefusal::NotConfirmed => t!("w11-auth-refused-not-confirmed"),
        RegisterRefusal::Other => t!("w11-auth-refused-other"),
    }
}

/// The refusal line, selectable with a Copy button; nothing when the server did not refuse.
fn refusal_line<'a>(refusal: Option<&RegisterRefusal>) -> Option<Element<'a, Message>> {
    refusal.map(|reason| crate::widgets::error_text::error_text(refusal_text(reason)))
}

/// The spinner with "Working…", while a request runs on a registration or reset page.
fn working<'a>(tokens: &Tokens) -> Element<'a, Message> {
    row![
        spinner_static(tokens.space.x4),
        line(tokens, tokens.colors.text_secondary, t!("w11-auth-working")),
    ]
    .spacing(tokens.space.x2)
    .into()
}

/// The repeat of the password: it shows the mismatch once something is typed in it.
fn confirm_field<'a>(state: &'a State) -> TextField<'a, Message> {
    let label = t!("w11-auth-confirm-password");
    let field = text_field(Some(label.as_str()), &state.confirm, "", |confirm| {
        Message::ConfirmChanged(Password(confirm))
    })
    .secure()
    .on_submit(Message::Submit);
    if state.confirm.is_empty() || state.passwords_match() {
        field
    } else {
        field.error(&t!("w11-auth-passwords-mismatch"))
    }
}

/// The create-account form: username, password and its repeat, then Create account and Go back.
fn register_form<'a>(state: &'a State, tokens: &Tokens) -> Element<'a, Message> {
    let busy = state.pending.is_some();
    let username_label = t!("auth-username");
    let username = text_field(
        Some(username_label.as_str()),
        &state.username,
        "",
        Message::UsernameChanged,
    )
    .on_submit(Message::Submit);
    let ready = !busy
        && !state.username.trim().is_empty()
        && !state.password.trim().is_empty()
        && state.passwords_match();
    let mut items: Vec<Element<'a, Message>> = vec![
        heading(tokens, t!("w11-auth-create-account")),
        username.width(Length::Fill).into(),
        password_field(&state.password).width(Length::Fill).into(),
        confirm_field(state).width(Length::Fill).into(),
    ];
    items.extend(refusal_line(state.refusal.as_ref()));
    items.extend(error_line(state.error.as_ref(), Form::Account));
    if busy {
        items.push(working(tokens));
    }
    items.push(
        button::wide(
            button::Kind::Primary,
            &t!("w11-auth-create-account"),
            ready.then_some(Message::Submit),
            button::Size::Medium,
        )
        .into(),
    );
    items.push(button::tertiary(&t!("w11-auth-back"), (!busy).then_some(Message::Back)).into());
    column(items).spacing(tokens.space.x4).into()
}

/// A registration stage the server asks for: its screen, the refusal and the errors, Go back.
fn stage_view<'a>(
    state: &'a State,
    stage: &'a RegisterStage,
    tokens: &Tokens,
) -> Element<'a, Message> {
    let busy = state.pending.is_some();
    let mut items = stage_body(state, stage, tokens, busy);
    items.extend(refusal_line(state.refusal.as_ref()));
    items.extend(error_line(state.error.as_ref(), Form::Account));
    if busy {
        items.push(working(tokens));
    }
    items.push(button::tertiary(&t!("w11-auth-back"), (!busy).then_some(Message::Back)).into());
    column(items).spacing(tokens.space.x4).into()
}

/// The content of one registration stage.
fn stage_body<'a>(
    state: &'a State,
    stage: &'a RegisterStage,
    tokens: &Tokens,
    busy: bool,
) -> Vec<Element<'a, Message>> {
    let secondary = tokens.colors.text_secondary;
    match stage {
        RegisterStage::Terms { policies } => {
            let mut items: Vec<Element<'a, Message>> = vec![
                heading(tokens, t!("w11-auth-terms-title")),
                line(tokens, secondary, t!("w11-auth-terms-intro")),
            ];
            for policy in policies {
                items.push(
                    button::link(&policy.name, Some(Message::OpenLink(policy.url.clone()))).into(),
                );
            }
            items.push(
                button::wide(
                    button::Kind::Primary,
                    &t!("w11-auth-accept"),
                    (!busy).then_some(Message::Submit),
                    button::Size::Medium,
                )
                .into(),
            );
            items
        }
        RegisterStage::Email => {
            let label = t!("w11-auth-email");
            let field = text_field(
                Some(label.as_str()),
                &state.email,
                "",
                Message::EmailChanged,
            )
            .on_submit(Message::Submit);
            let ready = !busy && !state.email.trim().is_empty();
            vec![
                heading(tokens, t!("w11-auth-email-stage-title")),
                field.width(Length::Fill).into(),
                button::wide(
                    button::Kind::Primary,
                    &t!("auth-continue"),
                    ready.then_some(Message::Submit),
                    button::Size::Medium,
                )
                .into(),
            ]
        }
        RegisterStage::EmailSent { email } => vec![
            heading(tokens, t!("w11-auth-email-sent-title")),
            line(
                tokens,
                secondary,
                t!("w11-auth-email-sent-body", email = email.as_str()),
            ),
            button::wide(
                button::Kind::Primary,
                &t!("w11-auth-email-verified"),
                (!busy).then_some(Message::Submit),
                button::Size::Medium,
            )
            .into(),
            button::link(
                &t!("w11-auth-resend"),
                (!busy).then_some(Message::ResendEmail),
            )
            .into(),
        ],
        RegisterStage::Token => {
            let label = t!("w11-auth-token-title");
            let field = text_field(
                Some(label.as_str()),
                &state.token,
                "",
                Message::TokenChanged,
            )
            .on_submit(Message::Submit);
            let ready = !busy && !state.token.trim().is_empty();
            vec![
                heading(tokens, t!("w11-auth-token-title")),
                line(tokens, secondary, t!("w11-auth-token-prompt")),
                field.width(Length::Fill).into(),
                button::wide(
                    button::Kind::Primary,
                    &t!("auth-continue"),
                    ready.then_some(Message::Submit),
                    button::Size::Medium,
                )
                .into(),
            ]
        }
        RegisterStage::Captcha { fallback_url } => vec![
            heading(tokens, t!("w11-auth-captcha-title")),
            line(tokens, secondary, t!("w11-auth-captcha-body")),
            button::wide(
                button::Kind::Secondary,
                &t!("w11-auth-captcha-start"),
                Some(Message::OpenLink(fallback_url.clone())),
                button::Size::Medium,
            )
            .into(),
            button::wide(
                button::Kind::Primary,
                &t!("auth-continue"),
                (!busy).then_some(Message::Submit),
                button::Size::Medium,
            )
            .into(),
        ],
        RegisterStage::Unsupported => vec![
            heading(tokens, t!("w11-auth-unsupported-title")),
            line(tokens, secondary, t!("w11-auth-unsupported-body")),
        ],
    }
}

/// The password reset at step `stage`, with the refusal and the errors of the step.
fn forgot_view<'a>(state: &'a State, stage: &ForgotStage, tokens: &Tokens) -> Element<'a, Message> {
    let busy = state.pending.is_some();
    let mut items = forgot_body(state, stage, tokens, busy);
    items.extend(refusal_line(state.refusal.as_ref()));
    items.extend(error_line(state.error.as_ref(), Form::Account));
    if busy {
        items.push(working(tokens));
    }
    if *stage != ForgotStage::Done {
        items.push(button::tertiary(&t!("w11-auth-back"), (!busy).then_some(Message::Back)).into());
    }
    column(items).spacing(tokens.space.x4).into()
}

/// The content of one step of the password reset.
fn forgot_body<'a>(
    state: &'a State,
    stage: &ForgotStage,
    tokens: &Tokens,
    busy: bool,
) -> Vec<Element<'a, Message>> {
    let secondary = tokens.colors.text_secondary;
    match stage {
        ForgotStage::Email => {
            let title = if state.refusal == Some(RegisterRefusal::EmailNotFound) {
                t!("w11-auth-reset-email-not-found-title")
            } else {
                t!("w11-auth-reset-title")
            };
            let homeserver = state.server().unwrap_or_default();
            let label = t!("w11-auth-email");
            let field = text_field(
                Some(label.as_str()),
                &state.email,
                "",
                Message::EmailChanged,
            )
            .on_submit(Message::Submit);
            let ready = !busy && !state.email.trim().is_empty();
            vec![
                heading(tokens, title),
                line(
                    tokens,
                    secondary,
                    t!("w11-auth-reset-intro", homeserver = homeserver.as_str()),
                ),
                field.width(Length::Fill).into(),
                button::wide(
                    button::Kind::Primary,
                    &t!("w11-auth-reset-send"),
                    ready.then_some(Message::Submit),
                    button::Size::Medium,
                )
                .into(),
            ]
        }
        ForgotStage::EmailSent => vec![
            heading(tokens, t!("w11-auth-reset-sent-title")),
            line(
                tokens,
                secondary,
                t!("w11-auth-reset-sent-body", email = state.email.as_str()),
            ),
            button::wide(
                button::Kind::Primary,
                &t!("w11-auth-email-verified"),
                (!busy).then_some(Message::Submit),
                button::Size::Medium,
            )
            .into(),
        ],
        ForgotStage::Reset => {
            let label = t!("w11-auth-reset-new-password");
            let password = text_field(Some(label.as_str()), &state.password, "", |text| {
                Message::PasswordChanged(Password(text))
            })
            .secure()
            .on_submit(Message::Submit);
            let ready = !busy && !state.password.trim().is_empty() && state.passwords_match();
            vec![
                heading(tokens, t!("w11-auth-reset-new-title")),
                password.width(Length::Fill).into(),
                confirm_field(state).width(Length::Fill).into(),
                checkbox(
                    t!("w11-auth-reset-logout-devices"),
                    state.logout_devices,
                    (!busy).then_some(Message::LogoutDevicesChanged),
                ),
                button::wide(
                    button::Kind::Primary,
                    &t!("w11-auth-reset-submit"),
                    ready.then_some(Message::Submit),
                    button::Size::Medium,
                )
                .into(),
            ]
        }
        ForgotStage::Done => vec![
            heading(tokens, t!("w11-auth-reset-done-title")),
            button::wide(
                button::Kind::Primary,
                &t!("w11-auth-reset-return"),
                Some(Message::Back),
                button::Size::Medium,
            )
            .into(),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continue_with_names_the_provider() {
        let provider = SsoProvider {
            id: "github".to_owned(),
            name: "GitHub".to_owned(),
        };
        assert_eq!(continue_with(&provider), "Continue with GitHub");
    }

    #[test]
    fn sign_in_hint_names_what_is_missing() {
        assert_eq!(
            sign_in_hint("", ""),
            Some("Enter a username and a password to sign in.".to_owned())
        );
        assert_eq!(
            sign_in_hint("  ", "secret"),
            Some("Enter a username to sign in.".to_owned())
        );
        assert_eq!(
            sign_in_hint("alice", " "),
            Some("Enter a password to sign in.".to_owned())
        );
    }

    #[test]
    fn sign_in_hint_is_hidden_when_both_are_filled() {
        assert_eq!(sign_in_hint("alice", "secret"), None);
    }

    #[test]
    fn account_forms_do_not_blame_the_password() {
        assert_eq!(
            error_text(&ErrorKind::Auth, Form::Account),
            t!("auth-error-other")
        );
        assert_eq!(
            error_text(&ErrorKind::Auth, Form::Login),
            t!("auth-error-credentials")
        );
    }

    #[test]
    fn an_account_already_signed_in_says_so() {
        assert_eq!(
            error_text(&ErrorKind::AccountOpen, Form::Login),
            "This account is already signed in."
        );
    }
}
