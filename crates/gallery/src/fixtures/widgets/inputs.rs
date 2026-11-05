//! Fixtures of the inputs page (W5.3b): the values of its form controls for each fixture.
//! Plain data, no network.

/// One choice of the radio group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Density {
    Compact,
    Cozy,
    Comfortable,
}

/// The options of the radio group, with their labels.
pub const DENSITIES: [(Density, &str); 3] = [
    (Density::Compact, "Compact"),
    (Density::Cozy, "Cozy"),
    (Density::Comfortable, "Comfortable"),
];

/// The options of the dropdown.
pub const LANGUAGES: [&str; 3] = ["English", "Français", "Deutsch"];

/// A label far longer than the field, to check that it wraps.
pub const LONG_LABEL: &str = "Full name, as it should appear to the people you talk to, with any middle names and the spelling you prefer for them";

/// A value far longer than the field, to check that it is clipped.
pub const LONG_VALUE: &str = "Ada Augusta Byron King, Countess of Lovelace, mathematician and writer, who published the first algorithm meant for a machine";

/// What the page shows: the controls' values, and whether the error texts and the disabled
/// state are on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Form {
    /// Label of the name field.
    pub name_label: String,
    /// Text of the name field.
    pub name: String,
    /// Text of the password field (hidden on screen).
    pub password: String,
    /// Whether the terms checkbox is ticked.
    pub accept: bool,
    /// Whether the notifications toggle is on.
    pub notify: bool,
    /// The option chosen in the radio group, if any.
    pub density: Option<Density>,
    /// The option chosen in the dropdown, if any.
    pub language: Option<&'static str>,
    /// Shows the error text of the name field, and the help text of the password field.
    pub errors: bool,
    /// Every control that can be disabled is disabled (the radio group and the dropdown
    /// cannot: iced has no disabled state for them).
    pub disabled: bool,
}

/// The form of the named fixture: `empty` (default), `filled`, `errors`, `disabled`.
pub fn form(fixture: &str) -> Form {
    let filled = Form {
        name_label: "Name".to_owned(),
        name: "Ada Lovelace".to_owned(),
        password: "correct horse".to_owned(),
        accept: true,
        notify: false,
        density: Some(Density::Cozy),
        language: Some("Français"),
        errors: false,
        disabled: false,
    };
    match fixture {
        "filled" => filled,
        "errors" => Form {
            name_label: LONG_LABEL.to_owned(),
            name: LONG_VALUE.to_owned(),
            password: "short".to_owned(),
            accept: false,
            notify: true,
            density: None,
            language: None,
            errors: true,
            ..filled
        },
        "disabled" => Form {
            disabled: true,
            ..filled
        },
        _ => Form {
            name_label: "Name".to_owned(),
            name: String::new(),
            password: String::new(),
            accept: false,
            notify: false,
            density: None,
            language: None,
            errors: false,
            disabled: false,
        },
    }
}
