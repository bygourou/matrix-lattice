//! Theme tokens (W5.2, D11): a runtime `Tokens` value that widgets read instead of
//! constants, so a theme can override any token. Palettes live in the sibling files.
//!
//! `Colors`, `Space` and `Font` are generated from `@vector-im/compound-design-tokens`
//! 11.3.1 by a one-off script. `Radius` is ours: Compound has no radius tokens.

mod dark;
mod dark_hc;
mod light;
mod light_hc;

use iced::Color;
use iced::font::Weight;

/// Every Compound colour token, one field per `--cpd-color-*` name (prefix dropped,
/// `-` replaced by `_`): the primitives, and the semantic aliases resolved for the
/// palette (`cpd-common-semantic.css` plus the theme overrides). Themes override a
/// token by its full Compound name with [`Colors::set`].
#[derive(Clone, Debug, PartialEq)]
pub struct Colors {
    /// `--cpd-color-theme-bg`
    pub theme_bg: Color,
    /// `--cpd-color-gray-100`
    pub gray_100: Color,
    /// `--cpd-color-gray-200`
    pub gray_200: Color,
    /// `--cpd-color-gray-300`
    pub gray_300: Color,
    /// `--cpd-color-gray-400`
    pub gray_400: Color,
    /// `--cpd-color-gray-500`
    pub gray_500: Color,
    /// `--cpd-color-gray-600`
    pub gray_600: Color,
    /// `--cpd-color-gray-700`
    pub gray_700: Color,
    /// `--cpd-color-gray-800`
    pub gray_800: Color,
    /// `--cpd-color-gray-900`
    pub gray_900: Color,
    /// `--cpd-color-gray-1000`
    pub gray_1000: Color,
    /// `--cpd-color-gray-1100`
    pub gray_1100: Color,
    /// `--cpd-color-gray-1200`
    pub gray_1200: Color,
    /// `--cpd-color-gray-1300`
    pub gray_1300: Color,
    /// `--cpd-color-gray-1400`
    pub gray_1400: Color,
    /// `--cpd-color-red-100`
    pub red_100: Color,
    /// `--cpd-color-red-200`
    pub red_200: Color,
    /// `--cpd-color-red-300`
    pub red_300: Color,
    /// `--cpd-color-red-400`
    pub red_400: Color,
    /// `--cpd-color-red-500`
    pub red_500: Color,
    /// `--cpd-color-red-600`
    pub red_600: Color,
    /// `--cpd-color-red-700`
    pub red_700: Color,
    /// `--cpd-color-red-800`
    pub red_800: Color,
    /// `--cpd-color-red-900`
    pub red_900: Color,
    /// `--cpd-color-red-1000`
    pub red_1000: Color,
    /// `--cpd-color-red-1100`
    pub red_1100: Color,
    /// `--cpd-color-red-1200`
    pub red_1200: Color,
    /// `--cpd-color-red-1300`
    pub red_1300: Color,
    /// `--cpd-color-red-1400`
    pub red_1400: Color,
    /// `--cpd-color-orange-100`
    pub orange_100: Color,
    /// `--cpd-color-orange-200`
    pub orange_200: Color,
    /// `--cpd-color-orange-300`
    pub orange_300: Color,
    /// `--cpd-color-orange-400`
    pub orange_400: Color,
    /// `--cpd-color-orange-500`
    pub orange_500: Color,
    /// `--cpd-color-orange-600`
    pub orange_600: Color,
    /// `--cpd-color-orange-700`
    pub orange_700: Color,
    /// `--cpd-color-orange-800`
    pub orange_800: Color,
    /// `--cpd-color-orange-900`
    pub orange_900: Color,
    /// `--cpd-color-orange-1000`
    pub orange_1000: Color,
    /// `--cpd-color-orange-1100`
    pub orange_1100: Color,
    /// `--cpd-color-orange-1200`
    pub orange_1200: Color,
    /// `--cpd-color-orange-1300`
    pub orange_1300: Color,
    /// `--cpd-color-orange-1400`
    pub orange_1400: Color,
    /// `--cpd-color-yellow-100`
    pub yellow_100: Color,
    /// `--cpd-color-yellow-200`
    pub yellow_200: Color,
    /// `--cpd-color-yellow-300`
    pub yellow_300: Color,
    /// `--cpd-color-yellow-400`
    pub yellow_400: Color,
    /// `--cpd-color-yellow-500`
    pub yellow_500: Color,
    /// `--cpd-color-yellow-600`
    pub yellow_600: Color,
    /// `--cpd-color-yellow-700`
    pub yellow_700: Color,
    /// `--cpd-color-yellow-800`
    pub yellow_800: Color,
    /// `--cpd-color-yellow-900`
    pub yellow_900: Color,
    /// `--cpd-color-yellow-1000`
    pub yellow_1000: Color,
    /// `--cpd-color-yellow-1100`
    pub yellow_1100: Color,
    /// `--cpd-color-yellow-1200`
    pub yellow_1200: Color,
    /// `--cpd-color-yellow-1300`
    pub yellow_1300: Color,
    /// `--cpd-color-yellow-1400`
    pub yellow_1400: Color,
    /// `--cpd-color-lime-100`
    pub lime_100: Color,
    /// `--cpd-color-lime-200`
    pub lime_200: Color,
    /// `--cpd-color-lime-300`
    pub lime_300: Color,
    /// `--cpd-color-lime-400`
    pub lime_400: Color,
    /// `--cpd-color-lime-500`
    pub lime_500: Color,
    /// `--cpd-color-lime-600`
    pub lime_600: Color,
    /// `--cpd-color-lime-700`
    pub lime_700: Color,
    /// `--cpd-color-lime-800`
    pub lime_800: Color,
    /// `--cpd-color-lime-900`
    pub lime_900: Color,
    /// `--cpd-color-lime-1000`
    pub lime_1000: Color,
    /// `--cpd-color-lime-1100`
    pub lime_1100: Color,
    /// `--cpd-color-lime-1200`
    pub lime_1200: Color,
    /// `--cpd-color-lime-1300`
    pub lime_1300: Color,
    /// `--cpd-color-lime-1400`
    pub lime_1400: Color,
    /// `--cpd-color-green-100`
    pub green_100: Color,
    /// `--cpd-color-green-200`
    pub green_200: Color,
    /// `--cpd-color-green-300`
    pub green_300: Color,
    /// `--cpd-color-green-400`
    pub green_400: Color,
    /// `--cpd-color-green-500`
    pub green_500: Color,
    /// `--cpd-color-green-600`
    pub green_600: Color,
    /// `--cpd-color-green-700`
    pub green_700: Color,
    /// `--cpd-color-green-800`
    pub green_800: Color,
    /// `--cpd-color-green-900`
    pub green_900: Color,
    /// `--cpd-color-green-1000`
    pub green_1000: Color,
    /// `--cpd-color-green-1100`
    pub green_1100: Color,
    /// `--cpd-color-green-1200`
    pub green_1200: Color,
    /// `--cpd-color-green-1300`
    pub green_1300: Color,
    /// `--cpd-color-green-1400`
    pub green_1400: Color,
    /// `--cpd-color-cyan-100`
    pub cyan_100: Color,
    /// `--cpd-color-cyan-200`
    pub cyan_200: Color,
    /// `--cpd-color-cyan-300`
    pub cyan_300: Color,
    /// `--cpd-color-cyan-400`
    pub cyan_400: Color,
    /// `--cpd-color-cyan-500`
    pub cyan_500: Color,
    /// `--cpd-color-cyan-600`
    pub cyan_600: Color,
    /// `--cpd-color-cyan-700`
    pub cyan_700: Color,
    /// `--cpd-color-cyan-800`
    pub cyan_800: Color,
    /// `--cpd-color-cyan-900`
    pub cyan_900: Color,
    /// `--cpd-color-cyan-1000`
    pub cyan_1000: Color,
    /// `--cpd-color-cyan-1100`
    pub cyan_1100: Color,
    /// `--cpd-color-cyan-1200`
    pub cyan_1200: Color,
    /// `--cpd-color-cyan-1300`
    pub cyan_1300: Color,
    /// `--cpd-color-cyan-1400`
    pub cyan_1400: Color,
    /// `--cpd-color-blue-100`
    pub blue_100: Color,
    /// `--cpd-color-blue-200`
    pub blue_200: Color,
    /// `--cpd-color-blue-300`
    pub blue_300: Color,
    /// `--cpd-color-blue-400`
    pub blue_400: Color,
    /// `--cpd-color-blue-500`
    pub blue_500: Color,
    /// `--cpd-color-blue-600`
    pub blue_600: Color,
    /// `--cpd-color-blue-700`
    pub blue_700: Color,
    /// `--cpd-color-blue-800`
    pub blue_800: Color,
    /// `--cpd-color-blue-900`
    pub blue_900: Color,
    /// `--cpd-color-blue-1000`
    pub blue_1000: Color,
    /// `--cpd-color-blue-1100`
    pub blue_1100: Color,
    /// `--cpd-color-blue-1200`
    pub blue_1200: Color,
    /// `--cpd-color-blue-1300`
    pub blue_1300: Color,
    /// `--cpd-color-blue-1400`
    pub blue_1400: Color,
    /// `--cpd-color-purple-100`
    pub purple_100: Color,
    /// `--cpd-color-purple-200`
    pub purple_200: Color,
    /// `--cpd-color-purple-300`
    pub purple_300: Color,
    /// `--cpd-color-purple-400`
    pub purple_400: Color,
    /// `--cpd-color-purple-500`
    pub purple_500: Color,
    /// `--cpd-color-purple-600`
    pub purple_600: Color,
    /// `--cpd-color-purple-700`
    pub purple_700: Color,
    /// `--cpd-color-purple-800`
    pub purple_800: Color,
    /// `--cpd-color-purple-900`
    pub purple_900: Color,
    /// `--cpd-color-purple-1000`
    pub purple_1000: Color,
    /// `--cpd-color-purple-1100`
    pub purple_1100: Color,
    /// `--cpd-color-purple-1200`
    pub purple_1200: Color,
    /// `--cpd-color-purple-1300`
    pub purple_1300: Color,
    /// `--cpd-color-purple-1400`
    pub purple_1400: Color,
    /// `--cpd-color-fuchsia-100`
    pub fuchsia_100: Color,
    /// `--cpd-color-fuchsia-200`
    pub fuchsia_200: Color,
    /// `--cpd-color-fuchsia-300`
    pub fuchsia_300: Color,
    /// `--cpd-color-fuchsia-400`
    pub fuchsia_400: Color,
    /// `--cpd-color-fuchsia-500`
    pub fuchsia_500: Color,
    /// `--cpd-color-fuchsia-600`
    pub fuchsia_600: Color,
    /// `--cpd-color-fuchsia-700`
    pub fuchsia_700: Color,
    /// `--cpd-color-fuchsia-800`
    pub fuchsia_800: Color,
    /// `--cpd-color-fuchsia-900`
    pub fuchsia_900: Color,
    /// `--cpd-color-fuchsia-1000`
    pub fuchsia_1000: Color,
    /// `--cpd-color-fuchsia-1100`
    pub fuchsia_1100: Color,
    /// `--cpd-color-fuchsia-1200`
    pub fuchsia_1200: Color,
    /// `--cpd-color-fuchsia-1300`
    pub fuchsia_1300: Color,
    /// `--cpd-color-fuchsia-1400`
    pub fuchsia_1400: Color,
    /// `--cpd-color-pink-100`
    pub pink_100: Color,
    /// `--cpd-color-pink-200`
    pub pink_200: Color,
    /// `--cpd-color-pink-300`
    pub pink_300: Color,
    /// `--cpd-color-pink-400`
    pub pink_400: Color,
    /// `--cpd-color-pink-500`
    pub pink_500: Color,
    /// `--cpd-color-pink-600`
    pub pink_600: Color,
    /// `--cpd-color-pink-700`
    pub pink_700: Color,
    /// `--cpd-color-pink-800`
    pub pink_800: Color,
    /// `--cpd-color-pink-900`
    pub pink_900: Color,
    /// `--cpd-color-pink-1000`
    pub pink_1000: Color,
    /// `--cpd-color-pink-1100`
    pub pink_1100: Color,
    /// `--cpd-color-pink-1200`
    pub pink_1200: Color,
    /// `--cpd-color-pink-1300`
    pub pink_1300: Color,
    /// `--cpd-color-pink-1400`
    pub pink_1400: Color,
    /// `--cpd-color-alpha-gray-100`
    pub alpha_gray_100: Color,
    /// `--cpd-color-alpha-gray-200`
    pub alpha_gray_200: Color,
    /// `--cpd-color-alpha-gray-300`
    pub alpha_gray_300: Color,
    /// `--cpd-color-alpha-gray-400`
    pub alpha_gray_400: Color,
    /// `--cpd-color-alpha-gray-500`
    pub alpha_gray_500: Color,
    /// `--cpd-color-alpha-gray-600`
    pub alpha_gray_600: Color,
    /// `--cpd-color-alpha-gray-700`
    pub alpha_gray_700: Color,
    /// `--cpd-color-alpha-gray-800`
    pub alpha_gray_800: Color,
    /// `--cpd-color-alpha-gray-900`
    pub alpha_gray_900: Color,
    /// `--cpd-color-alpha-gray-1000`
    pub alpha_gray_1000: Color,
    /// `--cpd-color-alpha-gray-1100`
    pub alpha_gray_1100: Color,
    /// `--cpd-color-alpha-gray-1200`
    pub alpha_gray_1200: Color,
    /// `--cpd-color-alpha-gray-1300`
    pub alpha_gray_1300: Color,
    /// `--cpd-color-alpha-gray-1400`
    pub alpha_gray_1400: Color,
    /// `--cpd-color-alpha-red-100`
    pub alpha_red_100: Color,
    /// `--cpd-color-alpha-red-200`
    pub alpha_red_200: Color,
    /// `--cpd-color-alpha-red-300`
    pub alpha_red_300: Color,
    /// `--cpd-color-alpha-red-400`
    pub alpha_red_400: Color,
    /// `--cpd-color-alpha-red-500`
    pub alpha_red_500: Color,
    /// `--cpd-color-alpha-red-600`
    pub alpha_red_600: Color,
    /// `--cpd-color-alpha-red-700`
    pub alpha_red_700: Color,
    /// `--cpd-color-alpha-red-800`
    pub alpha_red_800: Color,
    /// `--cpd-color-alpha-red-900`
    pub alpha_red_900: Color,
    /// `--cpd-color-alpha-red-1000`
    pub alpha_red_1000: Color,
    /// `--cpd-color-alpha-red-1100`
    pub alpha_red_1100: Color,
    /// `--cpd-color-alpha-red-1200`
    pub alpha_red_1200: Color,
    /// `--cpd-color-alpha-red-1300`
    pub alpha_red_1300: Color,
    /// `--cpd-color-alpha-red-1400`
    pub alpha_red_1400: Color,
    /// `--cpd-color-alpha-orange-100`
    pub alpha_orange_100: Color,
    /// `--cpd-color-alpha-orange-200`
    pub alpha_orange_200: Color,
    /// `--cpd-color-alpha-orange-300`
    pub alpha_orange_300: Color,
    /// `--cpd-color-alpha-orange-400`
    pub alpha_orange_400: Color,
    /// `--cpd-color-alpha-orange-500`
    pub alpha_orange_500: Color,
    /// `--cpd-color-alpha-orange-600`
    pub alpha_orange_600: Color,
    /// `--cpd-color-alpha-orange-700`
    pub alpha_orange_700: Color,
    /// `--cpd-color-alpha-orange-800`
    pub alpha_orange_800: Color,
    /// `--cpd-color-alpha-orange-900`
    pub alpha_orange_900: Color,
    /// `--cpd-color-alpha-orange-1000`
    pub alpha_orange_1000: Color,
    /// `--cpd-color-alpha-orange-1100`
    pub alpha_orange_1100: Color,
    /// `--cpd-color-alpha-orange-1200`
    pub alpha_orange_1200: Color,
    /// `--cpd-color-alpha-orange-1300`
    pub alpha_orange_1300: Color,
    /// `--cpd-color-alpha-orange-1400`
    pub alpha_orange_1400: Color,
    /// `--cpd-color-alpha-yellow-100`
    pub alpha_yellow_100: Color,
    /// `--cpd-color-alpha-yellow-200`
    pub alpha_yellow_200: Color,
    /// `--cpd-color-alpha-yellow-300`
    pub alpha_yellow_300: Color,
    /// `--cpd-color-alpha-yellow-400`
    pub alpha_yellow_400: Color,
    /// `--cpd-color-alpha-yellow-500`
    pub alpha_yellow_500: Color,
    /// `--cpd-color-alpha-yellow-600`
    pub alpha_yellow_600: Color,
    /// `--cpd-color-alpha-yellow-700`
    pub alpha_yellow_700: Color,
    /// `--cpd-color-alpha-yellow-800`
    pub alpha_yellow_800: Color,
    /// `--cpd-color-alpha-yellow-900`
    pub alpha_yellow_900: Color,
    /// `--cpd-color-alpha-yellow-1000`
    pub alpha_yellow_1000: Color,
    /// `--cpd-color-alpha-yellow-1100`
    pub alpha_yellow_1100: Color,
    /// `--cpd-color-alpha-yellow-1200`
    pub alpha_yellow_1200: Color,
    /// `--cpd-color-alpha-yellow-1300`
    pub alpha_yellow_1300: Color,
    /// `--cpd-color-alpha-yellow-1400`
    pub alpha_yellow_1400: Color,
    /// `--cpd-color-alpha-lime-100`
    pub alpha_lime_100: Color,
    /// `--cpd-color-alpha-lime-200`
    pub alpha_lime_200: Color,
    /// `--cpd-color-alpha-lime-300`
    pub alpha_lime_300: Color,
    /// `--cpd-color-alpha-lime-400`
    pub alpha_lime_400: Color,
    /// `--cpd-color-alpha-lime-500`
    pub alpha_lime_500: Color,
    /// `--cpd-color-alpha-lime-600`
    pub alpha_lime_600: Color,
    /// `--cpd-color-alpha-lime-700`
    pub alpha_lime_700: Color,
    /// `--cpd-color-alpha-lime-800`
    pub alpha_lime_800: Color,
    /// `--cpd-color-alpha-lime-900`
    pub alpha_lime_900: Color,
    /// `--cpd-color-alpha-lime-1000`
    pub alpha_lime_1000: Color,
    /// `--cpd-color-alpha-lime-1100`
    pub alpha_lime_1100: Color,
    /// `--cpd-color-alpha-lime-1200`
    pub alpha_lime_1200: Color,
    /// `--cpd-color-alpha-lime-1300`
    pub alpha_lime_1300: Color,
    /// `--cpd-color-alpha-lime-1400`
    pub alpha_lime_1400: Color,
    /// `--cpd-color-alpha-green-100`
    pub alpha_green_100: Color,
    /// `--cpd-color-alpha-green-200`
    pub alpha_green_200: Color,
    /// `--cpd-color-alpha-green-300`
    pub alpha_green_300: Color,
    /// `--cpd-color-alpha-green-400`
    pub alpha_green_400: Color,
    /// `--cpd-color-alpha-green-500`
    pub alpha_green_500: Color,
    /// `--cpd-color-alpha-green-600`
    pub alpha_green_600: Color,
    /// `--cpd-color-alpha-green-700`
    pub alpha_green_700: Color,
    /// `--cpd-color-alpha-green-800`
    pub alpha_green_800: Color,
    /// `--cpd-color-alpha-green-900`
    pub alpha_green_900: Color,
    /// `--cpd-color-alpha-green-1000`
    pub alpha_green_1000: Color,
    /// `--cpd-color-alpha-green-1100`
    pub alpha_green_1100: Color,
    /// `--cpd-color-alpha-green-1200`
    pub alpha_green_1200: Color,
    /// `--cpd-color-alpha-green-1300`
    pub alpha_green_1300: Color,
    /// `--cpd-color-alpha-green-1400`
    pub alpha_green_1400: Color,
    /// `--cpd-color-alpha-cyan-100`
    pub alpha_cyan_100: Color,
    /// `--cpd-color-alpha-cyan-200`
    pub alpha_cyan_200: Color,
    /// `--cpd-color-alpha-cyan-300`
    pub alpha_cyan_300: Color,
    /// `--cpd-color-alpha-cyan-400`
    pub alpha_cyan_400: Color,
    /// `--cpd-color-alpha-cyan-500`
    pub alpha_cyan_500: Color,
    /// `--cpd-color-alpha-cyan-600`
    pub alpha_cyan_600: Color,
    /// `--cpd-color-alpha-cyan-700`
    pub alpha_cyan_700: Color,
    /// `--cpd-color-alpha-cyan-800`
    pub alpha_cyan_800: Color,
    /// `--cpd-color-alpha-cyan-900`
    pub alpha_cyan_900: Color,
    /// `--cpd-color-alpha-cyan-1000`
    pub alpha_cyan_1000: Color,
    /// `--cpd-color-alpha-cyan-1100`
    pub alpha_cyan_1100: Color,
    /// `--cpd-color-alpha-cyan-1200`
    pub alpha_cyan_1200: Color,
    /// `--cpd-color-alpha-cyan-1300`
    pub alpha_cyan_1300: Color,
    /// `--cpd-color-alpha-cyan-1400`
    pub alpha_cyan_1400: Color,
    /// `--cpd-color-alpha-blue-100`
    pub alpha_blue_100: Color,
    /// `--cpd-color-alpha-blue-200`
    pub alpha_blue_200: Color,
    /// `--cpd-color-alpha-blue-300`
    pub alpha_blue_300: Color,
    /// `--cpd-color-alpha-blue-400`
    pub alpha_blue_400: Color,
    /// `--cpd-color-alpha-blue-500`
    pub alpha_blue_500: Color,
    /// `--cpd-color-alpha-blue-600`
    pub alpha_blue_600: Color,
    /// `--cpd-color-alpha-blue-700`
    pub alpha_blue_700: Color,
    /// `--cpd-color-alpha-blue-800`
    pub alpha_blue_800: Color,
    /// `--cpd-color-alpha-blue-900`
    pub alpha_blue_900: Color,
    /// `--cpd-color-alpha-blue-1000`
    pub alpha_blue_1000: Color,
    /// `--cpd-color-alpha-blue-1100`
    pub alpha_blue_1100: Color,
    /// `--cpd-color-alpha-blue-1200`
    pub alpha_blue_1200: Color,
    /// `--cpd-color-alpha-blue-1300`
    pub alpha_blue_1300: Color,
    /// `--cpd-color-alpha-blue-1400`
    pub alpha_blue_1400: Color,
    /// `--cpd-color-alpha-purple-100`
    pub alpha_purple_100: Color,
    /// `--cpd-color-alpha-purple-200`
    pub alpha_purple_200: Color,
    /// `--cpd-color-alpha-purple-300`
    pub alpha_purple_300: Color,
    /// `--cpd-color-alpha-purple-400`
    pub alpha_purple_400: Color,
    /// `--cpd-color-alpha-purple-500`
    pub alpha_purple_500: Color,
    /// `--cpd-color-alpha-purple-600`
    pub alpha_purple_600: Color,
    /// `--cpd-color-alpha-purple-700`
    pub alpha_purple_700: Color,
    /// `--cpd-color-alpha-purple-800`
    pub alpha_purple_800: Color,
    /// `--cpd-color-alpha-purple-900`
    pub alpha_purple_900: Color,
    /// `--cpd-color-alpha-purple-1000`
    pub alpha_purple_1000: Color,
    /// `--cpd-color-alpha-purple-1100`
    pub alpha_purple_1100: Color,
    /// `--cpd-color-alpha-purple-1200`
    pub alpha_purple_1200: Color,
    /// `--cpd-color-alpha-purple-1300`
    pub alpha_purple_1300: Color,
    /// `--cpd-color-alpha-purple-1400`
    pub alpha_purple_1400: Color,
    /// `--cpd-color-alpha-fuchsia-100`
    pub alpha_fuchsia_100: Color,
    /// `--cpd-color-alpha-fuchsia-200`
    pub alpha_fuchsia_200: Color,
    /// `--cpd-color-alpha-fuchsia-300`
    pub alpha_fuchsia_300: Color,
    /// `--cpd-color-alpha-fuchsia-400`
    pub alpha_fuchsia_400: Color,
    /// `--cpd-color-alpha-fuchsia-500`
    pub alpha_fuchsia_500: Color,
    /// `--cpd-color-alpha-fuchsia-600`
    pub alpha_fuchsia_600: Color,
    /// `--cpd-color-alpha-fuchsia-700`
    pub alpha_fuchsia_700: Color,
    /// `--cpd-color-alpha-fuchsia-800`
    pub alpha_fuchsia_800: Color,
    /// `--cpd-color-alpha-fuchsia-900`
    pub alpha_fuchsia_900: Color,
    /// `--cpd-color-alpha-fuchsia-1000`
    pub alpha_fuchsia_1000: Color,
    /// `--cpd-color-alpha-fuchsia-1100`
    pub alpha_fuchsia_1100: Color,
    /// `--cpd-color-alpha-fuchsia-1200`
    pub alpha_fuchsia_1200: Color,
    /// `--cpd-color-alpha-fuchsia-1300`
    pub alpha_fuchsia_1300: Color,
    /// `--cpd-color-alpha-fuchsia-1400`
    pub alpha_fuchsia_1400: Color,
    /// `--cpd-color-alpha-pink-100`
    pub alpha_pink_100: Color,
    /// `--cpd-color-alpha-pink-200`
    pub alpha_pink_200: Color,
    /// `--cpd-color-alpha-pink-300`
    pub alpha_pink_300: Color,
    /// `--cpd-color-alpha-pink-400`
    pub alpha_pink_400: Color,
    /// `--cpd-color-alpha-pink-500`
    pub alpha_pink_500: Color,
    /// `--cpd-color-alpha-pink-600`
    pub alpha_pink_600: Color,
    /// `--cpd-color-alpha-pink-700`
    pub alpha_pink_700: Color,
    /// `--cpd-color-alpha-pink-800`
    pub alpha_pink_800: Color,
    /// `--cpd-color-alpha-pink-900`
    pub alpha_pink_900: Color,
    /// `--cpd-color-alpha-pink-1000`
    pub alpha_pink_1000: Color,
    /// `--cpd-color-alpha-pink-1100`
    pub alpha_pink_1100: Color,
    /// `--cpd-color-alpha-pink-1200`
    pub alpha_pink_1200: Color,
    /// `--cpd-color-alpha-pink-1300`
    pub alpha_pink_1300: Color,
    /// `--cpd-color-alpha-pink-1400`
    pub alpha_pink_1400: Color,
    /// `--cpd-color-transparent`
    pub transparent: Color,
    /// `--cpd-color-text-primary`
    pub text_primary: Color,
    /// `--cpd-color-text-secondary`
    pub text_secondary: Color,
    /// `--cpd-color-text-disabled`
    pub text_disabled: Color,
    /// `--cpd-color-text-action-primary`
    pub text_action_primary: Color,
    /// `--cpd-color-text-action-accent`
    pub text_action_accent: Color,
    /// `--cpd-color-text-action-success`
    pub text_action_success: Color,
    /// `--cpd-color-text-link-external`
    pub text_link_external: Color,
    /// `--cpd-color-text-critical-primary`
    pub text_critical_primary: Color,
    /// `--cpd-color-text-success-primary`
    pub text_success_primary: Color,
    /// `--cpd-color-text-info-primary`
    pub text_info_primary: Color,
    /// `--cpd-color-text-on-solid-primary`
    pub text_on_solid_primary: Color,
    /// `--cpd-color-text-decorative-1`
    pub text_decorative_1: Color,
    /// `--cpd-color-text-decorative-2`
    pub text_decorative_2: Color,
    /// `--cpd-color-text-decorative-3`
    pub text_decorative_3: Color,
    /// `--cpd-color-text-decorative-4`
    pub text_decorative_4: Color,
    /// `--cpd-color-text-decorative-5`
    pub text_decorative_5: Color,
    /// `--cpd-color-text-decorative-6`
    pub text_decorative_6: Color,
    /// `--cpd-color-text-badge-accent`
    pub text_badge_accent: Color,
    /// `--cpd-color-text-badge-info`
    pub text_badge_info: Color,
    /// `--cpd-color-text-warning-primary`
    pub text_warning_primary: Color,
    /// `--cpd-color-bg-subtle-primary`
    pub bg_subtle_primary: Color,
    /// `--cpd-color-bg-subtle-secondary`
    pub bg_subtle_secondary: Color,
    /// `--cpd-color-bg-subtle-tertiary`
    pub bg_subtle_tertiary: Color,
    /// `--cpd-color-bg-canvas-default`
    pub bg_canvas_default: Color,
    /// `--cpd-color-bg-canvas-disabled`
    pub bg_canvas_disabled: Color,
    /// `--cpd-color-bg-action-primary-rest`
    pub bg_action_primary_rest: Color,
    /// `--cpd-color-bg-action-primary-hovered`
    pub bg_action_primary_hovered: Color,
    /// `--cpd-color-bg-action-primary-pressed`
    pub bg_action_primary_pressed: Color,
    /// `--cpd-color-bg-action-primary-disabled`
    pub bg_action_primary_disabled: Color,
    /// `--cpd-color-bg-action-secondary-rest`
    pub bg_action_secondary_rest: Color,
    /// `--cpd-color-bg-action-secondary-hovered`
    pub bg_action_secondary_hovered: Color,
    /// `--cpd-color-bg-action-secondary-pressed`
    pub bg_action_secondary_pressed: Color,
    /// `--cpd-color-bg-action-tertiary-rest`
    pub bg_action_tertiary_rest: Color,
    /// `--cpd-color-bg-action-tertiary-hovered`
    pub bg_action_tertiary_hovered: Color,
    /// `--cpd-color-bg-action-tertiary-selected`
    pub bg_action_tertiary_selected: Color,
    /// `--cpd-color-bg-critical-primary`
    pub bg_critical_primary: Color,
    /// `--cpd-color-bg-critical-hovered`
    pub bg_critical_hovered: Color,
    /// `--cpd-color-bg-critical-subtle`
    pub bg_critical_subtle: Color,
    /// `--cpd-color-bg-critical-subtle-hovered`
    pub bg_critical_subtle_hovered: Color,
    /// `--cpd-color-bg-success-subtle`
    pub bg_success_subtle: Color,
    /// `--cpd-color-bg-success-rest`
    pub bg_success_rest: Color,
    /// `--cpd-color-bg-success-hovered`
    pub bg_success_hovered: Color,
    /// `--cpd-color-bg-success-pressed`
    pub bg_success_pressed: Color,
    /// `--cpd-color-bg-info-subtle`
    pub bg_info_subtle: Color,
    /// `--cpd-color-bg-decorative-1`
    pub bg_decorative_1: Color,
    /// `--cpd-color-bg-decorative-2`
    pub bg_decorative_2: Color,
    /// `--cpd-color-bg-decorative-3`
    pub bg_decorative_3: Color,
    /// `--cpd-color-bg-decorative-4`
    pub bg_decorative_4: Color,
    /// `--cpd-color-bg-decorative-5`
    pub bg_decorative_5: Color,
    /// `--cpd-color-bg-decorative-6`
    pub bg_decorative_6: Color,
    /// `--cpd-color-bg-accent-rest`
    pub bg_accent_rest: Color,
    /// `--cpd-color-bg-accent-hovered`
    pub bg_accent_hovered: Color,
    /// `--cpd-color-bg-accent-pressed`
    pub bg_accent_pressed: Color,
    /// `--cpd-color-bg-accent-selected`
    pub bg_accent_selected: Color,
    /// `--cpd-color-bg-accent-subtle`
    pub bg_accent_subtle: Color,
    /// `--cpd-color-bg-badge-accent`
    pub bg_badge_accent: Color,
    /// `--cpd-color-bg-badge-info`
    pub bg_badge_info: Color,
    /// `--cpd-color-bg-badge-default`
    pub bg_badge_default: Color,
    /// `--cpd-color-bg-badge-primary`
    pub bg_badge_primary: Color,
    /// `--cpd-color-bg-badge-secondary`
    pub bg_badge_secondary: Color,
    /// `--cpd-color-bg-badge-critical`
    pub bg_badge_critical: Color,
    /// `--cpd-color-border-disabled`
    pub border_disabled: Color,
    /// `--cpd-color-border-focused`
    pub border_focused: Color,
    /// `--cpd-color-border-interactive-primary`
    pub border_interactive_primary: Color,
    /// `--cpd-color-border-interactive-secondary`
    pub border_interactive_secondary: Color,
    /// `--cpd-color-border-interactive-hovered`
    pub border_interactive_hovered: Color,
    /// `--cpd-color-border-interactive-pressed`
    pub border_interactive_pressed: Color,
    /// `--cpd-color-border-critical-primary`
    pub border_critical_primary: Color,
    /// `--cpd-color-border-critical-hovered`
    pub border_critical_hovered: Color,
    /// `--cpd-color-border-critical-subtle`
    pub border_critical_subtle: Color,
    /// `--cpd-color-border-success-subtle`
    pub border_success_subtle: Color,
    /// `--cpd-color-border-success-primary`
    pub border_success_primary: Color,
    /// `--cpd-color-border-info-subtle`
    pub border_info_subtle: Color,
    /// `--cpd-color-border-accent-subtle`
    pub border_accent_subtle: Color,
    /// `--cpd-color-border-accent-primary`
    pub border_accent_primary: Color,
    /// `--cpd-color-icon-primary`
    pub icon_primary: Color,
    /// `--cpd-color-icon-secondary`
    pub icon_secondary: Color,
    /// `--cpd-color-icon-tertiary`
    pub icon_tertiary: Color,
    /// `--cpd-color-icon-quaternary`
    pub icon_quaternary: Color,
    /// `--cpd-color-icon-disabled`
    pub icon_disabled: Color,
    /// `--cpd-color-icon-primary-alpha`
    pub icon_primary_alpha: Color,
    /// `--cpd-color-icon-secondary-alpha`
    pub icon_secondary_alpha: Color,
    /// `--cpd-color-icon-tertiary-alpha`
    pub icon_tertiary_alpha: Color,
    /// `--cpd-color-icon-quaternary-alpha`
    pub icon_quaternary_alpha: Color,
    /// `--cpd-color-icon-accent-tertiary`
    pub icon_accent_tertiary: Color,
    /// `--cpd-color-icon-accent-primary`
    pub icon_accent_primary: Color,
    /// `--cpd-color-icon-critical-primary`
    pub icon_critical_primary: Color,
    /// `--cpd-color-icon-success-primary`
    pub icon_success_primary: Color,
    /// `--cpd-color-icon-info-primary`
    pub icon_info_primary: Color,
    /// `--cpd-color-icon-on-solid-primary`
    pub icon_on_solid_primary: Color,
    /// `--cpd-color-icon-warning-primary`
    pub icon_warning_primary: Color,
    /// `--cpd-color-gradient-subtle-stop1`
    pub gradient_subtle_stop1: Color,
    /// `--cpd-color-gradient-subtle-stop2`
    pub gradient_subtle_stop2: Color,
    /// `--cpd-color-gradient-subtle-stop3`
    pub gradient_subtle_stop3: Color,
    /// `--cpd-color-gradient-subtle-stop4`
    pub gradient_subtle_stop4: Color,
    /// `--cpd-color-gradient-subtle-stop5`
    pub gradient_subtle_stop5: Color,
    /// `--cpd-color-gradient-subtle-stop6`
    pub gradient_subtle_stop6: Color,
    /// `--cpd-color-gradient-info-stop1`
    pub gradient_info_stop1: Color,
    /// `--cpd-color-gradient-info-stop2`
    pub gradient_info_stop2: Color,
    /// `--cpd-color-gradient-critical-stop1`
    pub gradient_critical_stop1: Color,
    /// `--cpd-color-gradient-critical-stop2`
    pub gradient_critical_stop2: Color,
    /// `--cpd-color-separator-primary`
    pub separator_primary: Color,
    /// `--cpd-color-separator-secondary`
    pub separator_secondary: Color,
    /// `--cpd-color-bg-canvas-default-level-1`
    pub bg_canvas_default_level_1: Color,
    /// `--cpd-color-bg-subtle-secondary-level-0`
    pub bg_subtle_secondary_level_0: Color,
    /// `--cpd-color-gradient-action-stop1`
    pub gradient_action_stop1: Color,
    /// `--cpd-color-gradient-action-stop2`
    pub gradient_action_stop2: Color,
    /// `--cpd-color-gradient-action-stop3`
    pub gradient_action_stop3: Color,
    /// `--cpd-color-gradient-action-stop4`
    pub gradient_action_stop4: Color,
}

impl Colors {
    /// The colour of a token by its full CSS name (`--cpd-color-theme-bg`),
    /// or `None` for an unknown name.
    pub fn get(&self, css_name: &str) -> Option<Color> {
        Some(match css_name {
            "--cpd-color-theme-bg" => self.theme_bg,
            "--cpd-color-gray-100" => self.gray_100,
            "--cpd-color-gray-200" => self.gray_200,
            "--cpd-color-gray-300" => self.gray_300,
            "--cpd-color-gray-400" => self.gray_400,
            "--cpd-color-gray-500" => self.gray_500,
            "--cpd-color-gray-600" => self.gray_600,
            "--cpd-color-gray-700" => self.gray_700,
            "--cpd-color-gray-800" => self.gray_800,
            "--cpd-color-gray-900" => self.gray_900,
            "--cpd-color-gray-1000" => self.gray_1000,
            "--cpd-color-gray-1100" => self.gray_1100,
            "--cpd-color-gray-1200" => self.gray_1200,
            "--cpd-color-gray-1300" => self.gray_1300,
            "--cpd-color-gray-1400" => self.gray_1400,
            "--cpd-color-red-100" => self.red_100,
            "--cpd-color-red-200" => self.red_200,
            "--cpd-color-red-300" => self.red_300,
            "--cpd-color-red-400" => self.red_400,
            "--cpd-color-red-500" => self.red_500,
            "--cpd-color-red-600" => self.red_600,
            "--cpd-color-red-700" => self.red_700,
            "--cpd-color-red-800" => self.red_800,
            "--cpd-color-red-900" => self.red_900,
            "--cpd-color-red-1000" => self.red_1000,
            "--cpd-color-red-1100" => self.red_1100,
            "--cpd-color-red-1200" => self.red_1200,
            "--cpd-color-red-1300" => self.red_1300,
            "--cpd-color-red-1400" => self.red_1400,
            "--cpd-color-orange-100" => self.orange_100,
            "--cpd-color-orange-200" => self.orange_200,
            "--cpd-color-orange-300" => self.orange_300,
            "--cpd-color-orange-400" => self.orange_400,
            "--cpd-color-orange-500" => self.orange_500,
            "--cpd-color-orange-600" => self.orange_600,
            "--cpd-color-orange-700" => self.orange_700,
            "--cpd-color-orange-800" => self.orange_800,
            "--cpd-color-orange-900" => self.orange_900,
            "--cpd-color-orange-1000" => self.orange_1000,
            "--cpd-color-orange-1100" => self.orange_1100,
            "--cpd-color-orange-1200" => self.orange_1200,
            "--cpd-color-orange-1300" => self.orange_1300,
            "--cpd-color-orange-1400" => self.orange_1400,
            "--cpd-color-yellow-100" => self.yellow_100,
            "--cpd-color-yellow-200" => self.yellow_200,
            "--cpd-color-yellow-300" => self.yellow_300,
            "--cpd-color-yellow-400" => self.yellow_400,
            "--cpd-color-yellow-500" => self.yellow_500,
            "--cpd-color-yellow-600" => self.yellow_600,
            "--cpd-color-yellow-700" => self.yellow_700,
            "--cpd-color-yellow-800" => self.yellow_800,
            "--cpd-color-yellow-900" => self.yellow_900,
            "--cpd-color-yellow-1000" => self.yellow_1000,
            "--cpd-color-yellow-1100" => self.yellow_1100,
            "--cpd-color-yellow-1200" => self.yellow_1200,
            "--cpd-color-yellow-1300" => self.yellow_1300,
            "--cpd-color-yellow-1400" => self.yellow_1400,
            "--cpd-color-lime-100" => self.lime_100,
            "--cpd-color-lime-200" => self.lime_200,
            "--cpd-color-lime-300" => self.lime_300,
            "--cpd-color-lime-400" => self.lime_400,
            "--cpd-color-lime-500" => self.lime_500,
            "--cpd-color-lime-600" => self.lime_600,
            "--cpd-color-lime-700" => self.lime_700,
            "--cpd-color-lime-800" => self.lime_800,
            "--cpd-color-lime-900" => self.lime_900,
            "--cpd-color-lime-1000" => self.lime_1000,
            "--cpd-color-lime-1100" => self.lime_1100,
            "--cpd-color-lime-1200" => self.lime_1200,
            "--cpd-color-lime-1300" => self.lime_1300,
            "--cpd-color-lime-1400" => self.lime_1400,
            "--cpd-color-green-100" => self.green_100,
            "--cpd-color-green-200" => self.green_200,
            "--cpd-color-green-300" => self.green_300,
            "--cpd-color-green-400" => self.green_400,
            "--cpd-color-green-500" => self.green_500,
            "--cpd-color-green-600" => self.green_600,
            "--cpd-color-green-700" => self.green_700,
            "--cpd-color-green-800" => self.green_800,
            "--cpd-color-green-900" => self.green_900,
            "--cpd-color-green-1000" => self.green_1000,
            "--cpd-color-green-1100" => self.green_1100,
            "--cpd-color-green-1200" => self.green_1200,
            "--cpd-color-green-1300" => self.green_1300,
            "--cpd-color-green-1400" => self.green_1400,
            "--cpd-color-cyan-100" => self.cyan_100,
            "--cpd-color-cyan-200" => self.cyan_200,
            "--cpd-color-cyan-300" => self.cyan_300,
            "--cpd-color-cyan-400" => self.cyan_400,
            "--cpd-color-cyan-500" => self.cyan_500,
            "--cpd-color-cyan-600" => self.cyan_600,
            "--cpd-color-cyan-700" => self.cyan_700,
            "--cpd-color-cyan-800" => self.cyan_800,
            "--cpd-color-cyan-900" => self.cyan_900,
            "--cpd-color-cyan-1000" => self.cyan_1000,
            "--cpd-color-cyan-1100" => self.cyan_1100,
            "--cpd-color-cyan-1200" => self.cyan_1200,
            "--cpd-color-cyan-1300" => self.cyan_1300,
            "--cpd-color-cyan-1400" => self.cyan_1400,
            "--cpd-color-blue-100" => self.blue_100,
            "--cpd-color-blue-200" => self.blue_200,
            "--cpd-color-blue-300" => self.blue_300,
            "--cpd-color-blue-400" => self.blue_400,
            "--cpd-color-blue-500" => self.blue_500,
            "--cpd-color-blue-600" => self.blue_600,
            "--cpd-color-blue-700" => self.blue_700,
            "--cpd-color-blue-800" => self.blue_800,
            "--cpd-color-blue-900" => self.blue_900,
            "--cpd-color-blue-1000" => self.blue_1000,
            "--cpd-color-blue-1100" => self.blue_1100,
            "--cpd-color-blue-1200" => self.blue_1200,
            "--cpd-color-blue-1300" => self.blue_1300,
            "--cpd-color-blue-1400" => self.blue_1400,
            "--cpd-color-purple-100" => self.purple_100,
            "--cpd-color-purple-200" => self.purple_200,
            "--cpd-color-purple-300" => self.purple_300,
            "--cpd-color-purple-400" => self.purple_400,
            "--cpd-color-purple-500" => self.purple_500,
            "--cpd-color-purple-600" => self.purple_600,
            "--cpd-color-purple-700" => self.purple_700,
            "--cpd-color-purple-800" => self.purple_800,
            "--cpd-color-purple-900" => self.purple_900,
            "--cpd-color-purple-1000" => self.purple_1000,
            "--cpd-color-purple-1100" => self.purple_1100,
            "--cpd-color-purple-1200" => self.purple_1200,
            "--cpd-color-purple-1300" => self.purple_1300,
            "--cpd-color-purple-1400" => self.purple_1400,
            "--cpd-color-fuchsia-100" => self.fuchsia_100,
            "--cpd-color-fuchsia-200" => self.fuchsia_200,
            "--cpd-color-fuchsia-300" => self.fuchsia_300,
            "--cpd-color-fuchsia-400" => self.fuchsia_400,
            "--cpd-color-fuchsia-500" => self.fuchsia_500,
            "--cpd-color-fuchsia-600" => self.fuchsia_600,
            "--cpd-color-fuchsia-700" => self.fuchsia_700,
            "--cpd-color-fuchsia-800" => self.fuchsia_800,
            "--cpd-color-fuchsia-900" => self.fuchsia_900,
            "--cpd-color-fuchsia-1000" => self.fuchsia_1000,
            "--cpd-color-fuchsia-1100" => self.fuchsia_1100,
            "--cpd-color-fuchsia-1200" => self.fuchsia_1200,
            "--cpd-color-fuchsia-1300" => self.fuchsia_1300,
            "--cpd-color-fuchsia-1400" => self.fuchsia_1400,
            "--cpd-color-pink-100" => self.pink_100,
            "--cpd-color-pink-200" => self.pink_200,
            "--cpd-color-pink-300" => self.pink_300,
            "--cpd-color-pink-400" => self.pink_400,
            "--cpd-color-pink-500" => self.pink_500,
            "--cpd-color-pink-600" => self.pink_600,
            "--cpd-color-pink-700" => self.pink_700,
            "--cpd-color-pink-800" => self.pink_800,
            "--cpd-color-pink-900" => self.pink_900,
            "--cpd-color-pink-1000" => self.pink_1000,
            "--cpd-color-pink-1100" => self.pink_1100,
            "--cpd-color-pink-1200" => self.pink_1200,
            "--cpd-color-pink-1300" => self.pink_1300,
            "--cpd-color-pink-1400" => self.pink_1400,
            "--cpd-color-alpha-gray-100" => self.alpha_gray_100,
            "--cpd-color-alpha-gray-200" => self.alpha_gray_200,
            "--cpd-color-alpha-gray-300" => self.alpha_gray_300,
            "--cpd-color-alpha-gray-400" => self.alpha_gray_400,
            "--cpd-color-alpha-gray-500" => self.alpha_gray_500,
            "--cpd-color-alpha-gray-600" => self.alpha_gray_600,
            "--cpd-color-alpha-gray-700" => self.alpha_gray_700,
            "--cpd-color-alpha-gray-800" => self.alpha_gray_800,
            "--cpd-color-alpha-gray-900" => self.alpha_gray_900,
            "--cpd-color-alpha-gray-1000" => self.alpha_gray_1000,
            "--cpd-color-alpha-gray-1100" => self.alpha_gray_1100,
            "--cpd-color-alpha-gray-1200" => self.alpha_gray_1200,
            "--cpd-color-alpha-gray-1300" => self.alpha_gray_1300,
            "--cpd-color-alpha-gray-1400" => self.alpha_gray_1400,
            "--cpd-color-alpha-red-100" => self.alpha_red_100,
            "--cpd-color-alpha-red-200" => self.alpha_red_200,
            "--cpd-color-alpha-red-300" => self.alpha_red_300,
            "--cpd-color-alpha-red-400" => self.alpha_red_400,
            "--cpd-color-alpha-red-500" => self.alpha_red_500,
            "--cpd-color-alpha-red-600" => self.alpha_red_600,
            "--cpd-color-alpha-red-700" => self.alpha_red_700,
            "--cpd-color-alpha-red-800" => self.alpha_red_800,
            "--cpd-color-alpha-red-900" => self.alpha_red_900,
            "--cpd-color-alpha-red-1000" => self.alpha_red_1000,
            "--cpd-color-alpha-red-1100" => self.alpha_red_1100,
            "--cpd-color-alpha-red-1200" => self.alpha_red_1200,
            "--cpd-color-alpha-red-1300" => self.alpha_red_1300,
            "--cpd-color-alpha-red-1400" => self.alpha_red_1400,
            "--cpd-color-alpha-orange-100" => self.alpha_orange_100,
            "--cpd-color-alpha-orange-200" => self.alpha_orange_200,
            "--cpd-color-alpha-orange-300" => self.alpha_orange_300,
            "--cpd-color-alpha-orange-400" => self.alpha_orange_400,
            "--cpd-color-alpha-orange-500" => self.alpha_orange_500,
            "--cpd-color-alpha-orange-600" => self.alpha_orange_600,
            "--cpd-color-alpha-orange-700" => self.alpha_orange_700,
            "--cpd-color-alpha-orange-800" => self.alpha_orange_800,
            "--cpd-color-alpha-orange-900" => self.alpha_orange_900,
            "--cpd-color-alpha-orange-1000" => self.alpha_orange_1000,
            "--cpd-color-alpha-orange-1100" => self.alpha_orange_1100,
            "--cpd-color-alpha-orange-1200" => self.alpha_orange_1200,
            "--cpd-color-alpha-orange-1300" => self.alpha_orange_1300,
            "--cpd-color-alpha-orange-1400" => self.alpha_orange_1400,
            "--cpd-color-alpha-yellow-100" => self.alpha_yellow_100,
            "--cpd-color-alpha-yellow-200" => self.alpha_yellow_200,
            "--cpd-color-alpha-yellow-300" => self.alpha_yellow_300,
            "--cpd-color-alpha-yellow-400" => self.alpha_yellow_400,
            "--cpd-color-alpha-yellow-500" => self.alpha_yellow_500,
            "--cpd-color-alpha-yellow-600" => self.alpha_yellow_600,
            "--cpd-color-alpha-yellow-700" => self.alpha_yellow_700,
            "--cpd-color-alpha-yellow-800" => self.alpha_yellow_800,
            "--cpd-color-alpha-yellow-900" => self.alpha_yellow_900,
            "--cpd-color-alpha-yellow-1000" => self.alpha_yellow_1000,
            "--cpd-color-alpha-yellow-1100" => self.alpha_yellow_1100,
            "--cpd-color-alpha-yellow-1200" => self.alpha_yellow_1200,
            "--cpd-color-alpha-yellow-1300" => self.alpha_yellow_1300,
            "--cpd-color-alpha-yellow-1400" => self.alpha_yellow_1400,
            "--cpd-color-alpha-lime-100" => self.alpha_lime_100,
            "--cpd-color-alpha-lime-200" => self.alpha_lime_200,
            "--cpd-color-alpha-lime-300" => self.alpha_lime_300,
            "--cpd-color-alpha-lime-400" => self.alpha_lime_400,
            "--cpd-color-alpha-lime-500" => self.alpha_lime_500,
            "--cpd-color-alpha-lime-600" => self.alpha_lime_600,
            "--cpd-color-alpha-lime-700" => self.alpha_lime_700,
            "--cpd-color-alpha-lime-800" => self.alpha_lime_800,
            "--cpd-color-alpha-lime-900" => self.alpha_lime_900,
            "--cpd-color-alpha-lime-1000" => self.alpha_lime_1000,
            "--cpd-color-alpha-lime-1100" => self.alpha_lime_1100,
            "--cpd-color-alpha-lime-1200" => self.alpha_lime_1200,
            "--cpd-color-alpha-lime-1300" => self.alpha_lime_1300,
            "--cpd-color-alpha-lime-1400" => self.alpha_lime_1400,
            "--cpd-color-alpha-green-100" => self.alpha_green_100,
            "--cpd-color-alpha-green-200" => self.alpha_green_200,
            "--cpd-color-alpha-green-300" => self.alpha_green_300,
            "--cpd-color-alpha-green-400" => self.alpha_green_400,
            "--cpd-color-alpha-green-500" => self.alpha_green_500,
            "--cpd-color-alpha-green-600" => self.alpha_green_600,
            "--cpd-color-alpha-green-700" => self.alpha_green_700,
            "--cpd-color-alpha-green-800" => self.alpha_green_800,
            "--cpd-color-alpha-green-900" => self.alpha_green_900,
            "--cpd-color-alpha-green-1000" => self.alpha_green_1000,
            "--cpd-color-alpha-green-1100" => self.alpha_green_1100,
            "--cpd-color-alpha-green-1200" => self.alpha_green_1200,
            "--cpd-color-alpha-green-1300" => self.alpha_green_1300,
            "--cpd-color-alpha-green-1400" => self.alpha_green_1400,
            "--cpd-color-alpha-cyan-100" => self.alpha_cyan_100,
            "--cpd-color-alpha-cyan-200" => self.alpha_cyan_200,
            "--cpd-color-alpha-cyan-300" => self.alpha_cyan_300,
            "--cpd-color-alpha-cyan-400" => self.alpha_cyan_400,
            "--cpd-color-alpha-cyan-500" => self.alpha_cyan_500,
            "--cpd-color-alpha-cyan-600" => self.alpha_cyan_600,
            "--cpd-color-alpha-cyan-700" => self.alpha_cyan_700,
            "--cpd-color-alpha-cyan-800" => self.alpha_cyan_800,
            "--cpd-color-alpha-cyan-900" => self.alpha_cyan_900,
            "--cpd-color-alpha-cyan-1000" => self.alpha_cyan_1000,
            "--cpd-color-alpha-cyan-1100" => self.alpha_cyan_1100,
            "--cpd-color-alpha-cyan-1200" => self.alpha_cyan_1200,
            "--cpd-color-alpha-cyan-1300" => self.alpha_cyan_1300,
            "--cpd-color-alpha-cyan-1400" => self.alpha_cyan_1400,
            "--cpd-color-alpha-blue-100" => self.alpha_blue_100,
            "--cpd-color-alpha-blue-200" => self.alpha_blue_200,
            "--cpd-color-alpha-blue-300" => self.alpha_blue_300,
            "--cpd-color-alpha-blue-400" => self.alpha_blue_400,
            "--cpd-color-alpha-blue-500" => self.alpha_blue_500,
            "--cpd-color-alpha-blue-600" => self.alpha_blue_600,
            "--cpd-color-alpha-blue-700" => self.alpha_blue_700,
            "--cpd-color-alpha-blue-800" => self.alpha_blue_800,
            "--cpd-color-alpha-blue-900" => self.alpha_blue_900,
            "--cpd-color-alpha-blue-1000" => self.alpha_blue_1000,
            "--cpd-color-alpha-blue-1100" => self.alpha_blue_1100,
            "--cpd-color-alpha-blue-1200" => self.alpha_blue_1200,
            "--cpd-color-alpha-blue-1300" => self.alpha_blue_1300,
            "--cpd-color-alpha-blue-1400" => self.alpha_blue_1400,
            "--cpd-color-alpha-purple-100" => self.alpha_purple_100,
            "--cpd-color-alpha-purple-200" => self.alpha_purple_200,
            "--cpd-color-alpha-purple-300" => self.alpha_purple_300,
            "--cpd-color-alpha-purple-400" => self.alpha_purple_400,
            "--cpd-color-alpha-purple-500" => self.alpha_purple_500,
            "--cpd-color-alpha-purple-600" => self.alpha_purple_600,
            "--cpd-color-alpha-purple-700" => self.alpha_purple_700,
            "--cpd-color-alpha-purple-800" => self.alpha_purple_800,
            "--cpd-color-alpha-purple-900" => self.alpha_purple_900,
            "--cpd-color-alpha-purple-1000" => self.alpha_purple_1000,
            "--cpd-color-alpha-purple-1100" => self.alpha_purple_1100,
            "--cpd-color-alpha-purple-1200" => self.alpha_purple_1200,
            "--cpd-color-alpha-purple-1300" => self.alpha_purple_1300,
            "--cpd-color-alpha-purple-1400" => self.alpha_purple_1400,
            "--cpd-color-alpha-fuchsia-100" => self.alpha_fuchsia_100,
            "--cpd-color-alpha-fuchsia-200" => self.alpha_fuchsia_200,
            "--cpd-color-alpha-fuchsia-300" => self.alpha_fuchsia_300,
            "--cpd-color-alpha-fuchsia-400" => self.alpha_fuchsia_400,
            "--cpd-color-alpha-fuchsia-500" => self.alpha_fuchsia_500,
            "--cpd-color-alpha-fuchsia-600" => self.alpha_fuchsia_600,
            "--cpd-color-alpha-fuchsia-700" => self.alpha_fuchsia_700,
            "--cpd-color-alpha-fuchsia-800" => self.alpha_fuchsia_800,
            "--cpd-color-alpha-fuchsia-900" => self.alpha_fuchsia_900,
            "--cpd-color-alpha-fuchsia-1000" => self.alpha_fuchsia_1000,
            "--cpd-color-alpha-fuchsia-1100" => self.alpha_fuchsia_1100,
            "--cpd-color-alpha-fuchsia-1200" => self.alpha_fuchsia_1200,
            "--cpd-color-alpha-fuchsia-1300" => self.alpha_fuchsia_1300,
            "--cpd-color-alpha-fuchsia-1400" => self.alpha_fuchsia_1400,
            "--cpd-color-alpha-pink-100" => self.alpha_pink_100,
            "--cpd-color-alpha-pink-200" => self.alpha_pink_200,
            "--cpd-color-alpha-pink-300" => self.alpha_pink_300,
            "--cpd-color-alpha-pink-400" => self.alpha_pink_400,
            "--cpd-color-alpha-pink-500" => self.alpha_pink_500,
            "--cpd-color-alpha-pink-600" => self.alpha_pink_600,
            "--cpd-color-alpha-pink-700" => self.alpha_pink_700,
            "--cpd-color-alpha-pink-800" => self.alpha_pink_800,
            "--cpd-color-alpha-pink-900" => self.alpha_pink_900,
            "--cpd-color-alpha-pink-1000" => self.alpha_pink_1000,
            "--cpd-color-alpha-pink-1100" => self.alpha_pink_1100,
            "--cpd-color-alpha-pink-1200" => self.alpha_pink_1200,
            "--cpd-color-alpha-pink-1300" => self.alpha_pink_1300,
            "--cpd-color-alpha-pink-1400" => self.alpha_pink_1400,
            "--cpd-color-transparent" => self.transparent,
            "--cpd-color-text-primary" => self.text_primary,
            "--cpd-color-text-secondary" => self.text_secondary,
            "--cpd-color-text-disabled" => self.text_disabled,
            "--cpd-color-text-action-primary" => self.text_action_primary,
            "--cpd-color-text-action-accent" => self.text_action_accent,
            "--cpd-color-text-action-success" => self.text_action_success,
            "--cpd-color-text-link-external" => self.text_link_external,
            "--cpd-color-text-critical-primary" => self.text_critical_primary,
            "--cpd-color-text-success-primary" => self.text_success_primary,
            "--cpd-color-text-info-primary" => self.text_info_primary,
            "--cpd-color-text-on-solid-primary" => self.text_on_solid_primary,
            "--cpd-color-text-decorative-1" => self.text_decorative_1,
            "--cpd-color-text-decorative-2" => self.text_decorative_2,
            "--cpd-color-text-decorative-3" => self.text_decorative_3,
            "--cpd-color-text-decorative-4" => self.text_decorative_4,
            "--cpd-color-text-decorative-5" => self.text_decorative_5,
            "--cpd-color-text-decorative-6" => self.text_decorative_6,
            "--cpd-color-text-badge-accent" => self.text_badge_accent,
            "--cpd-color-text-badge-info" => self.text_badge_info,
            "--cpd-color-text-warning-primary" => self.text_warning_primary,
            "--cpd-color-bg-subtle-primary" => self.bg_subtle_primary,
            "--cpd-color-bg-subtle-secondary" => self.bg_subtle_secondary,
            "--cpd-color-bg-subtle-tertiary" => self.bg_subtle_tertiary,
            "--cpd-color-bg-canvas-default" => self.bg_canvas_default,
            "--cpd-color-bg-canvas-disabled" => self.bg_canvas_disabled,
            "--cpd-color-bg-action-primary-rest" => self.bg_action_primary_rest,
            "--cpd-color-bg-action-primary-hovered" => self.bg_action_primary_hovered,
            "--cpd-color-bg-action-primary-pressed" => self.bg_action_primary_pressed,
            "--cpd-color-bg-action-primary-disabled" => self.bg_action_primary_disabled,
            "--cpd-color-bg-action-secondary-rest" => self.bg_action_secondary_rest,
            "--cpd-color-bg-action-secondary-hovered" => self.bg_action_secondary_hovered,
            "--cpd-color-bg-action-secondary-pressed" => self.bg_action_secondary_pressed,
            "--cpd-color-bg-action-tertiary-rest" => self.bg_action_tertiary_rest,
            "--cpd-color-bg-action-tertiary-hovered" => self.bg_action_tertiary_hovered,
            "--cpd-color-bg-action-tertiary-selected" => self.bg_action_tertiary_selected,
            "--cpd-color-bg-critical-primary" => self.bg_critical_primary,
            "--cpd-color-bg-critical-hovered" => self.bg_critical_hovered,
            "--cpd-color-bg-critical-subtle" => self.bg_critical_subtle,
            "--cpd-color-bg-critical-subtle-hovered" => self.bg_critical_subtle_hovered,
            "--cpd-color-bg-success-subtle" => self.bg_success_subtle,
            "--cpd-color-bg-success-rest" => self.bg_success_rest,
            "--cpd-color-bg-success-hovered" => self.bg_success_hovered,
            "--cpd-color-bg-success-pressed" => self.bg_success_pressed,
            "--cpd-color-bg-info-subtle" => self.bg_info_subtle,
            "--cpd-color-bg-decorative-1" => self.bg_decorative_1,
            "--cpd-color-bg-decorative-2" => self.bg_decorative_2,
            "--cpd-color-bg-decorative-3" => self.bg_decorative_3,
            "--cpd-color-bg-decorative-4" => self.bg_decorative_4,
            "--cpd-color-bg-decorative-5" => self.bg_decorative_5,
            "--cpd-color-bg-decorative-6" => self.bg_decorative_6,
            "--cpd-color-bg-accent-rest" => self.bg_accent_rest,
            "--cpd-color-bg-accent-hovered" => self.bg_accent_hovered,
            "--cpd-color-bg-accent-pressed" => self.bg_accent_pressed,
            "--cpd-color-bg-accent-selected" => self.bg_accent_selected,
            "--cpd-color-bg-accent-subtle" => self.bg_accent_subtle,
            "--cpd-color-bg-badge-accent" => self.bg_badge_accent,
            "--cpd-color-bg-badge-info" => self.bg_badge_info,
            "--cpd-color-bg-badge-default" => self.bg_badge_default,
            "--cpd-color-bg-badge-primary" => self.bg_badge_primary,
            "--cpd-color-bg-badge-secondary" => self.bg_badge_secondary,
            "--cpd-color-bg-badge-critical" => self.bg_badge_critical,
            "--cpd-color-border-disabled" => self.border_disabled,
            "--cpd-color-border-focused" => self.border_focused,
            "--cpd-color-border-interactive-primary" => self.border_interactive_primary,
            "--cpd-color-border-interactive-secondary" => self.border_interactive_secondary,
            "--cpd-color-border-interactive-hovered" => self.border_interactive_hovered,
            "--cpd-color-border-interactive-pressed" => self.border_interactive_pressed,
            "--cpd-color-border-critical-primary" => self.border_critical_primary,
            "--cpd-color-border-critical-hovered" => self.border_critical_hovered,
            "--cpd-color-border-critical-subtle" => self.border_critical_subtle,
            "--cpd-color-border-success-subtle" => self.border_success_subtle,
            "--cpd-color-border-success-primary" => self.border_success_primary,
            "--cpd-color-border-info-subtle" => self.border_info_subtle,
            "--cpd-color-border-accent-subtle" => self.border_accent_subtle,
            "--cpd-color-border-accent-primary" => self.border_accent_primary,
            "--cpd-color-icon-primary" => self.icon_primary,
            "--cpd-color-icon-secondary" => self.icon_secondary,
            "--cpd-color-icon-tertiary" => self.icon_tertiary,
            "--cpd-color-icon-quaternary" => self.icon_quaternary,
            "--cpd-color-icon-disabled" => self.icon_disabled,
            "--cpd-color-icon-primary-alpha" => self.icon_primary_alpha,
            "--cpd-color-icon-secondary-alpha" => self.icon_secondary_alpha,
            "--cpd-color-icon-tertiary-alpha" => self.icon_tertiary_alpha,
            "--cpd-color-icon-quaternary-alpha" => self.icon_quaternary_alpha,
            "--cpd-color-icon-accent-tertiary" => self.icon_accent_tertiary,
            "--cpd-color-icon-accent-primary" => self.icon_accent_primary,
            "--cpd-color-icon-critical-primary" => self.icon_critical_primary,
            "--cpd-color-icon-success-primary" => self.icon_success_primary,
            "--cpd-color-icon-info-primary" => self.icon_info_primary,
            "--cpd-color-icon-on-solid-primary" => self.icon_on_solid_primary,
            "--cpd-color-icon-warning-primary" => self.icon_warning_primary,
            "--cpd-color-gradient-subtle-stop1" => self.gradient_subtle_stop1,
            "--cpd-color-gradient-subtle-stop2" => self.gradient_subtle_stop2,
            "--cpd-color-gradient-subtle-stop3" => self.gradient_subtle_stop3,
            "--cpd-color-gradient-subtle-stop4" => self.gradient_subtle_stop4,
            "--cpd-color-gradient-subtle-stop5" => self.gradient_subtle_stop5,
            "--cpd-color-gradient-subtle-stop6" => self.gradient_subtle_stop6,
            "--cpd-color-gradient-info-stop1" => self.gradient_info_stop1,
            "--cpd-color-gradient-info-stop2" => self.gradient_info_stop2,
            "--cpd-color-gradient-critical-stop1" => self.gradient_critical_stop1,
            "--cpd-color-gradient-critical-stop2" => self.gradient_critical_stop2,
            "--cpd-color-separator-primary" => self.separator_primary,
            "--cpd-color-separator-secondary" => self.separator_secondary,
            "--cpd-color-bg-canvas-default-level-1" => self.bg_canvas_default_level_1,
            "--cpd-color-bg-subtle-secondary-level-0" => self.bg_subtle_secondary_level_0,
            "--cpd-color-gradient-action-stop1" => self.gradient_action_stop1,
            "--cpd-color-gradient-action-stop2" => self.gradient_action_stop2,
            "--cpd-color-gradient-action-stop3" => self.gradient_action_stop3,
            "--cpd-color-gradient-action-stop4" => self.gradient_action_stop4,
            _ => return None,
        })
    }

    /// Overrides a token by its full CSS name. Returns `false` and changes
    /// nothing for an unknown name.
    pub fn set(&mut self, css_name: &str, color: Color) -> bool {
        let slot = match css_name {
            "--cpd-color-theme-bg" => &mut self.theme_bg,
            "--cpd-color-gray-100" => &mut self.gray_100,
            "--cpd-color-gray-200" => &mut self.gray_200,
            "--cpd-color-gray-300" => &mut self.gray_300,
            "--cpd-color-gray-400" => &mut self.gray_400,
            "--cpd-color-gray-500" => &mut self.gray_500,
            "--cpd-color-gray-600" => &mut self.gray_600,
            "--cpd-color-gray-700" => &mut self.gray_700,
            "--cpd-color-gray-800" => &mut self.gray_800,
            "--cpd-color-gray-900" => &mut self.gray_900,
            "--cpd-color-gray-1000" => &mut self.gray_1000,
            "--cpd-color-gray-1100" => &mut self.gray_1100,
            "--cpd-color-gray-1200" => &mut self.gray_1200,
            "--cpd-color-gray-1300" => &mut self.gray_1300,
            "--cpd-color-gray-1400" => &mut self.gray_1400,
            "--cpd-color-red-100" => &mut self.red_100,
            "--cpd-color-red-200" => &mut self.red_200,
            "--cpd-color-red-300" => &mut self.red_300,
            "--cpd-color-red-400" => &mut self.red_400,
            "--cpd-color-red-500" => &mut self.red_500,
            "--cpd-color-red-600" => &mut self.red_600,
            "--cpd-color-red-700" => &mut self.red_700,
            "--cpd-color-red-800" => &mut self.red_800,
            "--cpd-color-red-900" => &mut self.red_900,
            "--cpd-color-red-1000" => &mut self.red_1000,
            "--cpd-color-red-1100" => &mut self.red_1100,
            "--cpd-color-red-1200" => &mut self.red_1200,
            "--cpd-color-red-1300" => &mut self.red_1300,
            "--cpd-color-red-1400" => &mut self.red_1400,
            "--cpd-color-orange-100" => &mut self.orange_100,
            "--cpd-color-orange-200" => &mut self.orange_200,
            "--cpd-color-orange-300" => &mut self.orange_300,
            "--cpd-color-orange-400" => &mut self.orange_400,
            "--cpd-color-orange-500" => &mut self.orange_500,
            "--cpd-color-orange-600" => &mut self.orange_600,
            "--cpd-color-orange-700" => &mut self.orange_700,
            "--cpd-color-orange-800" => &mut self.orange_800,
            "--cpd-color-orange-900" => &mut self.orange_900,
            "--cpd-color-orange-1000" => &mut self.orange_1000,
            "--cpd-color-orange-1100" => &mut self.orange_1100,
            "--cpd-color-orange-1200" => &mut self.orange_1200,
            "--cpd-color-orange-1300" => &mut self.orange_1300,
            "--cpd-color-orange-1400" => &mut self.orange_1400,
            "--cpd-color-yellow-100" => &mut self.yellow_100,
            "--cpd-color-yellow-200" => &mut self.yellow_200,
            "--cpd-color-yellow-300" => &mut self.yellow_300,
            "--cpd-color-yellow-400" => &mut self.yellow_400,
            "--cpd-color-yellow-500" => &mut self.yellow_500,
            "--cpd-color-yellow-600" => &mut self.yellow_600,
            "--cpd-color-yellow-700" => &mut self.yellow_700,
            "--cpd-color-yellow-800" => &mut self.yellow_800,
            "--cpd-color-yellow-900" => &mut self.yellow_900,
            "--cpd-color-yellow-1000" => &mut self.yellow_1000,
            "--cpd-color-yellow-1100" => &mut self.yellow_1100,
            "--cpd-color-yellow-1200" => &mut self.yellow_1200,
            "--cpd-color-yellow-1300" => &mut self.yellow_1300,
            "--cpd-color-yellow-1400" => &mut self.yellow_1400,
            "--cpd-color-lime-100" => &mut self.lime_100,
            "--cpd-color-lime-200" => &mut self.lime_200,
            "--cpd-color-lime-300" => &mut self.lime_300,
            "--cpd-color-lime-400" => &mut self.lime_400,
            "--cpd-color-lime-500" => &mut self.lime_500,
            "--cpd-color-lime-600" => &mut self.lime_600,
            "--cpd-color-lime-700" => &mut self.lime_700,
            "--cpd-color-lime-800" => &mut self.lime_800,
            "--cpd-color-lime-900" => &mut self.lime_900,
            "--cpd-color-lime-1000" => &mut self.lime_1000,
            "--cpd-color-lime-1100" => &mut self.lime_1100,
            "--cpd-color-lime-1200" => &mut self.lime_1200,
            "--cpd-color-lime-1300" => &mut self.lime_1300,
            "--cpd-color-lime-1400" => &mut self.lime_1400,
            "--cpd-color-green-100" => &mut self.green_100,
            "--cpd-color-green-200" => &mut self.green_200,
            "--cpd-color-green-300" => &mut self.green_300,
            "--cpd-color-green-400" => &mut self.green_400,
            "--cpd-color-green-500" => &mut self.green_500,
            "--cpd-color-green-600" => &mut self.green_600,
            "--cpd-color-green-700" => &mut self.green_700,
            "--cpd-color-green-800" => &mut self.green_800,
            "--cpd-color-green-900" => &mut self.green_900,
            "--cpd-color-green-1000" => &mut self.green_1000,
            "--cpd-color-green-1100" => &mut self.green_1100,
            "--cpd-color-green-1200" => &mut self.green_1200,
            "--cpd-color-green-1300" => &mut self.green_1300,
            "--cpd-color-green-1400" => &mut self.green_1400,
            "--cpd-color-cyan-100" => &mut self.cyan_100,
            "--cpd-color-cyan-200" => &mut self.cyan_200,
            "--cpd-color-cyan-300" => &mut self.cyan_300,
            "--cpd-color-cyan-400" => &mut self.cyan_400,
            "--cpd-color-cyan-500" => &mut self.cyan_500,
            "--cpd-color-cyan-600" => &mut self.cyan_600,
            "--cpd-color-cyan-700" => &mut self.cyan_700,
            "--cpd-color-cyan-800" => &mut self.cyan_800,
            "--cpd-color-cyan-900" => &mut self.cyan_900,
            "--cpd-color-cyan-1000" => &mut self.cyan_1000,
            "--cpd-color-cyan-1100" => &mut self.cyan_1100,
            "--cpd-color-cyan-1200" => &mut self.cyan_1200,
            "--cpd-color-cyan-1300" => &mut self.cyan_1300,
            "--cpd-color-cyan-1400" => &mut self.cyan_1400,
            "--cpd-color-blue-100" => &mut self.blue_100,
            "--cpd-color-blue-200" => &mut self.blue_200,
            "--cpd-color-blue-300" => &mut self.blue_300,
            "--cpd-color-blue-400" => &mut self.blue_400,
            "--cpd-color-blue-500" => &mut self.blue_500,
            "--cpd-color-blue-600" => &mut self.blue_600,
            "--cpd-color-blue-700" => &mut self.blue_700,
            "--cpd-color-blue-800" => &mut self.blue_800,
            "--cpd-color-blue-900" => &mut self.blue_900,
            "--cpd-color-blue-1000" => &mut self.blue_1000,
            "--cpd-color-blue-1100" => &mut self.blue_1100,
            "--cpd-color-blue-1200" => &mut self.blue_1200,
            "--cpd-color-blue-1300" => &mut self.blue_1300,
            "--cpd-color-blue-1400" => &mut self.blue_1400,
            "--cpd-color-purple-100" => &mut self.purple_100,
            "--cpd-color-purple-200" => &mut self.purple_200,
            "--cpd-color-purple-300" => &mut self.purple_300,
            "--cpd-color-purple-400" => &mut self.purple_400,
            "--cpd-color-purple-500" => &mut self.purple_500,
            "--cpd-color-purple-600" => &mut self.purple_600,
            "--cpd-color-purple-700" => &mut self.purple_700,
            "--cpd-color-purple-800" => &mut self.purple_800,
            "--cpd-color-purple-900" => &mut self.purple_900,
            "--cpd-color-purple-1000" => &mut self.purple_1000,
            "--cpd-color-purple-1100" => &mut self.purple_1100,
            "--cpd-color-purple-1200" => &mut self.purple_1200,
            "--cpd-color-purple-1300" => &mut self.purple_1300,
            "--cpd-color-purple-1400" => &mut self.purple_1400,
            "--cpd-color-fuchsia-100" => &mut self.fuchsia_100,
            "--cpd-color-fuchsia-200" => &mut self.fuchsia_200,
            "--cpd-color-fuchsia-300" => &mut self.fuchsia_300,
            "--cpd-color-fuchsia-400" => &mut self.fuchsia_400,
            "--cpd-color-fuchsia-500" => &mut self.fuchsia_500,
            "--cpd-color-fuchsia-600" => &mut self.fuchsia_600,
            "--cpd-color-fuchsia-700" => &mut self.fuchsia_700,
            "--cpd-color-fuchsia-800" => &mut self.fuchsia_800,
            "--cpd-color-fuchsia-900" => &mut self.fuchsia_900,
            "--cpd-color-fuchsia-1000" => &mut self.fuchsia_1000,
            "--cpd-color-fuchsia-1100" => &mut self.fuchsia_1100,
            "--cpd-color-fuchsia-1200" => &mut self.fuchsia_1200,
            "--cpd-color-fuchsia-1300" => &mut self.fuchsia_1300,
            "--cpd-color-fuchsia-1400" => &mut self.fuchsia_1400,
            "--cpd-color-pink-100" => &mut self.pink_100,
            "--cpd-color-pink-200" => &mut self.pink_200,
            "--cpd-color-pink-300" => &mut self.pink_300,
            "--cpd-color-pink-400" => &mut self.pink_400,
            "--cpd-color-pink-500" => &mut self.pink_500,
            "--cpd-color-pink-600" => &mut self.pink_600,
            "--cpd-color-pink-700" => &mut self.pink_700,
            "--cpd-color-pink-800" => &mut self.pink_800,
            "--cpd-color-pink-900" => &mut self.pink_900,
            "--cpd-color-pink-1000" => &mut self.pink_1000,
            "--cpd-color-pink-1100" => &mut self.pink_1100,
            "--cpd-color-pink-1200" => &mut self.pink_1200,
            "--cpd-color-pink-1300" => &mut self.pink_1300,
            "--cpd-color-pink-1400" => &mut self.pink_1400,
            "--cpd-color-alpha-gray-100" => &mut self.alpha_gray_100,
            "--cpd-color-alpha-gray-200" => &mut self.alpha_gray_200,
            "--cpd-color-alpha-gray-300" => &mut self.alpha_gray_300,
            "--cpd-color-alpha-gray-400" => &mut self.alpha_gray_400,
            "--cpd-color-alpha-gray-500" => &mut self.alpha_gray_500,
            "--cpd-color-alpha-gray-600" => &mut self.alpha_gray_600,
            "--cpd-color-alpha-gray-700" => &mut self.alpha_gray_700,
            "--cpd-color-alpha-gray-800" => &mut self.alpha_gray_800,
            "--cpd-color-alpha-gray-900" => &mut self.alpha_gray_900,
            "--cpd-color-alpha-gray-1000" => &mut self.alpha_gray_1000,
            "--cpd-color-alpha-gray-1100" => &mut self.alpha_gray_1100,
            "--cpd-color-alpha-gray-1200" => &mut self.alpha_gray_1200,
            "--cpd-color-alpha-gray-1300" => &mut self.alpha_gray_1300,
            "--cpd-color-alpha-gray-1400" => &mut self.alpha_gray_1400,
            "--cpd-color-alpha-red-100" => &mut self.alpha_red_100,
            "--cpd-color-alpha-red-200" => &mut self.alpha_red_200,
            "--cpd-color-alpha-red-300" => &mut self.alpha_red_300,
            "--cpd-color-alpha-red-400" => &mut self.alpha_red_400,
            "--cpd-color-alpha-red-500" => &mut self.alpha_red_500,
            "--cpd-color-alpha-red-600" => &mut self.alpha_red_600,
            "--cpd-color-alpha-red-700" => &mut self.alpha_red_700,
            "--cpd-color-alpha-red-800" => &mut self.alpha_red_800,
            "--cpd-color-alpha-red-900" => &mut self.alpha_red_900,
            "--cpd-color-alpha-red-1000" => &mut self.alpha_red_1000,
            "--cpd-color-alpha-red-1100" => &mut self.alpha_red_1100,
            "--cpd-color-alpha-red-1200" => &mut self.alpha_red_1200,
            "--cpd-color-alpha-red-1300" => &mut self.alpha_red_1300,
            "--cpd-color-alpha-red-1400" => &mut self.alpha_red_1400,
            "--cpd-color-alpha-orange-100" => &mut self.alpha_orange_100,
            "--cpd-color-alpha-orange-200" => &mut self.alpha_orange_200,
            "--cpd-color-alpha-orange-300" => &mut self.alpha_orange_300,
            "--cpd-color-alpha-orange-400" => &mut self.alpha_orange_400,
            "--cpd-color-alpha-orange-500" => &mut self.alpha_orange_500,
            "--cpd-color-alpha-orange-600" => &mut self.alpha_orange_600,
            "--cpd-color-alpha-orange-700" => &mut self.alpha_orange_700,
            "--cpd-color-alpha-orange-800" => &mut self.alpha_orange_800,
            "--cpd-color-alpha-orange-900" => &mut self.alpha_orange_900,
            "--cpd-color-alpha-orange-1000" => &mut self.alpha_orange_1000,
            "--cpd-color-alpha-orange-1100" => &mut self.alpha_orange_1100,
            "--cpd-color-alpha-orange-1200" => &mut self.alpha_orange_1200,
            "--cpd-color-alpha-orange-1300" => &mut self.alpha_orange_1300,
            "--cpd-color-alpha-orange-1400" => &mut self.alpha_orange_1400,
            "--cpd-color-alpha-yellow-100" => &mut self.alpha_yellow_100,
            "--cpd-color-alpha-yellow-200" => &mut self.alpha_yellow_200,
            "--cpd-color-alpha-yellow-300" => &mut self.alpha_yellow_300,
            "--cpd-color-alpha-yellow-400" => &mut self.alpha_yellow_400,
            "--cpd-color-alpha-yellow-500" => &mut self.alpha_yellow_500,
            "--cpd-color-alpha-yellow-600" => &mut self.alpha_yellow_600,
            "--cpd-color-alpha-yellow-700" => &mut self.alpha_yellow_700,
            "--cpd-color-alpha-yellow-800" => &mut self.alpha_yellow_800,
            "--cpd-color-alpha-yellow-900" => &mut self.alpha_yellow_900,
            "--cpd-color-alpha-yellow-1000" => &mut self.alpha_yellow_1000,
            "--cpd-color-alpha-yellow-1100" => &mut self.alpha_yellow_1100,
            "--cpd-color-alpha-yellow-1200" => &mut self.alpha_yellow_1200,
            "--cpd-color-alpha-yellow-1300" => &mut self.alpha_yellow_1300,
            "--cpd-color-alpha-yellow-1400" => &mut self.alpha_yellow_1400,
            "--cpd-color-alpha-lime-100" => &mut self.alpha_lime_100,
            "--cpd-color-alpha-lime-200" => &mut self.alpha_lime_200,
            "--cpd-color-alpha-lime-300" => &mut self.alpha_lime_300,
            "--cpd-color-alpha-lime-400" => &mut self.alpha_lime_400,
            "--cpd-color-alpha-lime-500" => &mut self.alpha_lime_500,
            "--cpd-color-alpha-lime-600" => &mut self.alpha_lime_600,
            "--cpd-color-alpha-lime-700" => &mut self.alpha_lime_700,
            "--cpd-color-alpha-lime-800" => &mut self.alpha_lime_800,
            "--cpd-color-alpha-lime-900" => &mut self.alpha_lime_900,
            "--cpd-color-alpha-lime-1000" => &mut self.alpha_lime_1000,
            "--cpd-color-alpha-lime-1100" => &mut self.alpha_lime_1100,
            "--cpd-color-alpha-lime-1200" => &mut self.alpha_lime_1200,
            "--cpd-color-alpha-lime-1300" => &mut self.alpha_lime_1300,
            "--cpd-color-alpha-lime-1400" => &mut self.alpha_lime_1400,
            "--cpd-color-alpha-green-100" => &mut self.alpha_green_100,
            "--cpd-color-alpha-green-200" => &mut self.alpha_green_200,
            "--cpd-color-alpha-green-300" => &mut self.alpha_green_300,
            "--cpd-color-alpha-green-400" => &mut self.alpha_green_400,
            "--cpd-color-alpha-green-500" => &mut self.alpha_green_500,
            "--cpd-color-alpha-green-600" => &mut self.alpha_green_600,
            "--cpd-color-alpha-green-700" => &mut self.alpha_green_700,
            "--cpd-color-alpha-green-800" => &mut self.alpha_green_800,
            "--cpd-color-alpha-green-900" => &mut self.alpha_green_900,
            "--cpd-color-alpha-green-1000" => &mut self.alpha_green_1000,
            "--cpd-color-alpha-green-1100" => &mut self.alpha_green_1100,
            "--cpd-color-alpha-green-1200" => &mut self.alpha_green_1200,
            "--cpd-color-alpha-green-1300" => &mut self.alpha_green_1300,
            "--cpd-color-alpha-green-1400" => &mut self.alpha_green_1400,
            "--cpd-color-alpha-cyan-100" => &mut self.alpha_cyan_100,
            "--cpd-color-alpha-cyan-200" => &mut self.alpha_cyan_200,
            "--cpd-color-alpha-cyan-300" => &mut self.alpha_cyan_300,
            "--cpd-color-alpha-cyan-400" => &mut self.alpha_cyan_400,
            "--cpd-color-alpha-cyan-500" => &mut self.alpha_cyan_500,
            "--cpd-color-alpha-cyan-600" => &mut self.alpha_cyan_600,
            "--cpd-color-alpha-cyan-700" => &mut self.alpha_cyan_700,
            "--cpd-color-alpha-cyan-800" => &mut self.alpha_cyan_800,
            "--cpd-color-alpha-cyan-900" => &mut self.alpha_cyan_900,
            "--cpd-color-alpha-cyan-1000" => &mut self.alpha_cyan_1000,
            "--cpd-color-alpha-cyan-1100" => &mut self.alpha_cyan_1100,
            "--cpd-color-alpha-cyan-1200" => &mut self.alpha_cyan_1200,
            "--cpd-color-alpha-cyan-1300" => &mut self.alpha_cyan_1300,
            "--cpd-color-alpha-cyan-1400" => &mut self.alpha_cyan_1400,
            "--cpd-color-alpha-blue-100" => &mut self.alpha_blue_100,
            "--cpd-color-alpha-blue-200" => &mut self.alpha_blue_200,
            "--cpd-color-alpha-blue-300" => &mut self.alpha_blue_300,
            "--cpd-color-alpha-blue-400" => &mut self.alpha_blue_400,
            "--cpd-color-alpha-blue-500" => &mut self.alpha_blue_500,
            "--cpd-color-alpha-blue-600" => &mut self.alpha_blue_600,
            "--cpd-color-alpha-blue-700" => &mut self.alpha_blue_700,
            "--cpd-color-alpha-blue-800" => &mut self.alpha_blue_800,
            "--cpd-color-alpha-blue-900" => &mut self.alpha_blue_900,
            "--cpd-color-alpha-blue-1000" => &mut self.alpha_blue_1000,
            "--cpd-color-alpha-blue-1100" => &mut self.alpha_blue_1100,
            "--cpd-color-alpha-blue-1200" => &mut self.alpha_blue_1200,
            "--cpd-color-alpha-blue-1300" => &mut self.alpha_blue_1300,
            "--cpd-color-alpha-blue-1400" => &mut self.alpha_blue_1400,
            "--cpd-color-alpha-purple-100" => &mut self.alpha_purple_100,
            "--cpd-color-alpha-purple-200" => &mut self.alpha_purple_200,
            "--cpd-color-alpha-purple-300" => &mut self.alpha_purple_300,
            "--cpd-color-alpha-purple-400" => &mut self.alpha_purple_400,
            "--cpd-color-alpha-purple-500" => &mut self.alpha_purple_500,
            "--cpd-color-alpha-purple-600" => &mut self.alpha_purple_600,
            "--cpd-color-alpha-purple-700" => &mut self.alpha_purple_700,
            "--cpd-color-alpha-purple-800" => &mut self.alpha_purple_800,
            "--cpd-color-alpha-purple-900" => &mut self.alpha_purple_900,
            "--cpd-color-alpha-purple-1000" => &mut self.alpha_purple_1000,
            "--cpd-color-alpha-purple-1100" => &mut self.alpha_purple_1100,
            "--cpd-color-alpha-purple-1200" => &mut self.alpha_purple_1200,
            "--cpd-color-alpha-purple-1300" => &mut self.alpha_purple_1300,
            "--cpd-color-alpha-purple-1400" => &mut self.alpha_purple_1400,
            "--cpd-color-alpha-fuchsia-100" => &mut self.alpha_fuchsia_100,
            "--cpd-color-alpha-fuchsia-200" => &mut self.alpha_fuchsia_200,
            "--cpd-color-alpha-fuchsia-300" => &mut self.alpha_fuchsia_300,
            "--cpd-color-alpha-fuchsia-400" => &mut self.alpha_fuchsia_400,
            "--cpd-color-alpha-fuchsia-500" => &mut self.alpha_fuchsia_500,
            "--cpd-color-alpha-fuchsia-600" => &mut self.alpha_fuchsia_600,
            "--cpd-color-alpha-fuchsia-700" => &mut self.alpha_fuchsia_700,
            "--cpd-color-alpha-fuchsia-800" => &mut self.alpha_fuchsia_800,
            "--cpd-color-alpha-fuchsia-900" => &mut self.alpha_fuchsia_900,
            "--cpd-color-alpha-fuchsia-1000" => &mut self.alpha_fuchsia_1000,
            "--cpd-color-alpha-fuchsia-1100" => &mut self.alpha_fuchsia_1100,
            "--cpd-color-alpha-fuchsia-1200" => &mut self.alpha_fuchsia_1200,
            "--cpd-color-alpha-fuchsia-1300" => &mut self.alpha_fuchsia_1300,
            "--cpd-color-alpha-fuchsia-1400" => &mut self.alpha_fuchsia_1400,
            "--cpd-color-alpha-pink-100" => &mut self.alpha_pink_100,
            "--cpd-color-alpha-pink-200" => &mut self.alpha_pink_200,
            "--cpd-color-alpha-pink-300" => &mut self.alpha_pink_300,
            "--cpd-color-alpha-pink-400" => &mut self.alpha_pink_400,
            "--cpd-color-alpha-pink-500" => &mut self.alpha_pink_500,
            "--cpd-color-alpha-pink-600" => &mut self.alpha_pink_600,
            "--cpd-color-alpha-pink-700" => &mut self.alpha_pink_700,
            "--cpd-color-alpha-pink-800" => &mut self.alpha_pink_800,
            "--cpd-color-alpha-pink-900" => &mut self.alpha_pink_900,
            "--cpd-color-alpha-pink-1000" => &mut self.alpha_pink_1000,
            "--cpd-color-alpha-pink-1100" => &mut self.alpha_pink_1100,
            "--cpd-color-alpha-pink-1200" => &mut self.alpha_pink_1200,
            "--cpd-color-alpha-pink-1300" => &mut self.alpha_pink_1300,
            "--cpd-color-alpha-pink-1400" => &mut self.alpha_pink_1400,
            "--cpd-color-transparent" => &mut self.transparent,
            "--cpd-color-text-primary" => &mut self.text_primary,
            "--cpd-color-text-secondary" => &mut self.text_secondary,
            "--cpd-color-text-disabled" => &mut self.text_disabled,
            "--cpd-color-text-action-primary" => &mut self.text_action_primary,
            "--cpd-color-text-action-accent" => &mut self.text_action_accent,
            "--cpd-color-text-action-success" => &mut self.text_action_success,
            "--cpd-color-text-link-external" => &mut self.text_link_external,
            "--cpd-color-text-critical-primary" => &mut self.text_critical_primary,
            "--cpd-color-text-success-primary" => &mut self.text_success_primary,
            "--cpd-color-text-info-primary" => &mut self.text_info_primary,
            "--cpd-color-text-on-solid-primary" => &mut self.text_on_solid_primary,
            "--cpd-color-text-decorative-1" => &mut self.text_decorative_1,
            "--cpd-color-text-decorative-2" => &mut self.text_decorative_2,
            "--cpd-color-text-decorative-3" => &mut self.text_decorative_3,
            "--cpd-color-text-decorative-4" => &mut self.text_decorative_4,
            "--cpd-color-text-decorative-5" => &mut self.text_decorative_5,
            "--cpd-color-text-decorative-6" => &mut self.text_decorative_6,
            "--cpd-color-text-badge-accent" => &mut self.text_badge_accent,
            "--cpd-color-text-badge-info" => &mut self.text_badge_info,
            "--cpd-color-text-warning-primary" => &mut self.text_warning_primary,
            "--cpd-color-bg-subtle-primary" => &mut self.bg_subtle_primary,
            "--cpd-color-bg-subtle-secondary" => &mut self.bg_subtle_secondary,
            "--cpd-color-bg-subtle-tertiary" => &mut self.bg_subtle_tertiary,
            "--cpd-color-bg-canvas-default" => &mut self.bg_canvas_default,
            "--cpd-color-bg-canvas-disabled" => &mut self.bg_canvas_disabled,
            "--cpd-color-bg-action-primary-rest" => &mut self.bg_action_primary_rest,
            "--cpd-color-bg-action-primary-hovered" => &mut self.bg_action_primary_hovered,
            "--cpd-color-bg-action-primary-pressed" => &mut self.bg_action_primary_pressed,
            "--cpd-color-bg-action-primary-disabled" => &mut self.bg_action_primary_disabled,
            "--cpd-color-bg-action-secondary-rest" => &mut self.bg_action_secondary_rest,
            "--cpd-color-bg-action-secondary-hovered" => &mut self.bg_action_secondary_hovered,
            "--cpd-color-bg-action-secondary-pressed" => &mut self.bg_action_secondary_pressed,
            "--cpd-color-bg-action-tertiary-rest" => &mut self.bg_action_tertiary_rest,
            "--cpd-color-bg-action-tertiary-hovered" => &mut self.bg_action_tertiary_hovered,
            "--cpd-color-bg-action-tertiary-selected" => &mut self.bg_action_tertiary_selected,
            "--cpd-color-bg-critical-primary" => &mut self.bg_critical_primary,
            "--cpd-color-bg-critical-hovered" => &mut self.bg_critical_hovered,
            "--cpd-color-bg-critical-subtle" => &mut self.bg_critical_subtle,
            "--cpd-color-bg-critical-subtle-hovered" => &mut self.bg_critical_subtle_hovered,
            "--cpd-color-bg-success-subtle" => &mut self.bg_success_subtle,
            "--cpd-color-bg-success-rest" => &mut self.bg_success_rest,
            "--cpd-color-bg-success-hovered" => &mut self.bg_success_hovered,
            "--cpd-color-bg-success-pressed" => &mut self.bg_success_pressed,
            "--cpd-color-bg-info-subtle" => &mut self.bg_info_subtle,
            "--cpd-color-bg-decorative-1" => &mut self.bg_decorative_1,
            "--cpd-color-bg-decorative-2" => &mut self.bg_decorative_2,
            "--cpd-color-bg-decorative-3" => &mut self.bg_decorative_3,
            "--cpd-color-bg-decorative-4" => &mut self.bg_decorative_4,
            "--cpd-color-bg-decorative-5" => &mut self.bg_decorative_5,
            "--cpd-color-bg-decorative-6" => &mut self.bg_decorative_6,
            "--cpd-color-bg-accent-rest" => &mut self.bg_accent_rest,
            "--cpd-color-bg-accent-hovered" => &mut self.bg_accent_hovered,
            "--cpd-color-bg-accent-pressed" => &mut self.bg_accent_pressed,
            "--cpd-color-bg-accent-selected" => &mut self.bg_accent_selected,
            "--cpd-color-bg-accent-subtle" => &mut self.bg_accent_subtle,
            "--cpd-color-bg-badge-accent" => &mut self.bg_badge_accent,
            "--cpd-color-bg-badge-info" => &mut self.bg_badge_info,
            "--cpd-color-bg-badge-default" => &mut self.bg_badge_default,
            "--cpd-color-bg-badge-primary" => &mut self.bg_badge_primary,
            "--cpd-color-bg-badge-secondary" => &mut self.bg_badge_secondary,
            "--cpd-color-bg-badge-critical" => &mut self.bg_badge_critical,
            "--cpd-color-border-disabled" => &mut self.border_disabled,
            "--cpd-color-border-focused" => &mut self.border_focused,
            "--cpd-color-border-interactive-primary" => &mut self.border_interactive_primary,
            "--cpd-color-border-interactive-secondary" => &mut self.border_interactive_secondary,
            "--cpd-color-border-interactive-hovered" => &mut self.border_interactive_hovered,
            "--cpd-color-border-interactive-pressed" => &mut self.border_interactive_pressed,
            "--cpd-color-border-critical-primary" => &mut self.border_critical_primary,
            "--cpd-color-border-critical-hovered" => &mut self.border_critical_hovered,
            "--cpd-color-border-critical-subtle" => &mut self.border_critical_subtle,
            "--cpd-color-border-success-subtle" => &mut self.border_success_subtle,
            "--cpd-color-border-success-primary" => &mut self.border_success_primary,
            "--cpd-color-border-info-subtle" => &mut self.border_info_subtle,
            "--cpd-color-border-accent-subtle" => &mut self.border_accent_subtle,
            "--cpd-color-border-accent-primary" => &mut self.border_accent_primary,
            "--cpd-color-icon-primary" => &mut self.icon_primary,
            "--cpd-color-icon-secondary" => &mut self.icon_secondary,
            "--cpd-color-icon-tertiary" => &mut self.icon_tertiary,
            "--cpd-color-icon-quaternary" => &mut self.icon_quaternary,
            "--cpd-color-icon-disabled" => &mut self.icon_disabled,
            "--cpd-color-icon-primary-alpha" => &mut self.icon_primary_alpha,
            "--cpd-color-icon-secondary-alpha" => &mut self.icon_secondary_alpha,
            "--cpd-color-icon-tertiary-alpha" => &mut self.icon_tertiary_alpha,
            "--cpd-color-icon-quaternary-alpha" => &mut self.icon_quaternary_alpha,
            "--cpd-color-icon-accent-tertiary" => &mut self.icon_accent_tertiary,
            "--cpd-color-icon-accent-primary" => &mut self.icon_accent_primary,
            "--cpd-color-icon-critical-primary" => &mut self.icon_critical_primary,
            "--cpd-color-icon-success-primary" => &mut self.icon_success_primary,
            "--cpd-color-icon-info-primary" => &mut self.icon_info_primary,
            "--cpd-color-icon-on-solid-primary" => &mut self.icon_on_solid_primary,
            "--cpd-color-icon-warning-primary" => &mut self.icon_warning_primary,
            "--cpd-color-gradient-subtle-stop1" => &mut self.gradient_subtle_stop1,
            "--cpd-color-gradient-subtle-stop2" => &mut self.gradient_subtle_stop2,
            "--cpd-color-gradient-subtle-stop3" => &mut self.gradient_subtle_stop3,
            "--cpd-color-gradient-subtle-stop4" => &mut self.gradient_subtle_stop4,
            "--cpd-color-gradient-subtle-stop5" => &mut self.gradient_subtle_stop5,
            "--cpd-color-gradient-subtle-stop6" => &mut self.gradient_subtle_stop6,
            "--cpd-color-gradient-info-stop1" => &mut self.gradient_info_stop1,
            "--cpd-color-gradient-info-stop2" => &mut self.gradient_info_stop2,
            "--cpd-color-gradient-critical-stop1" => &mut self.gradient_critical_stop1,
            "--cpd-color-gradient-critical-stop2" => &mut self.gradient_critical_stop2,
            "--cpd-color-separator-primary" => &mut self.separator_primary,
            "--cpd-color-separator-secondary" => &mut self.separator_secondary,
            "--cpd-color-bg-canvas-default-level-1" => &mut self.bg_canvas_default_level_1,
            "--cpd-color-bg-subtle-secondary-level-0" => &mut self.bg_subtle_secondary_level_0,
            "--cpd-color-gradient-action-stop1" => &mut self.gradient_action_stop1,
            "--cpd-color-gradient-action-stop2" => &mut self.gradient_action_stop2,
            "--cpd-color-gradient-action-stop3" => &mut self.gradient_action_stop3,
            "--cpd-color-gradient-action-stop4" => &mut self.gradient_action_stop4,
            _ => return false,
        };
        *slot = color;
        true
    }
}

/// Spacing in px (`--cpd-space-*`, `cpd-common-base.css`). `x1` is `scale` (4px).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Space {
    /// `--cpd-space-scale`
    pub scale: f32,
    /// `--cpd-space-0x`
    pub x0: f32,
    /// `--cpd-space-6x`
    pub x6: f32,
    /// `--cpd-space-10x`
    pub x10: f32,
    /// `--cpd-space-11x`
    pub x11: f32,
    /// `--cpd-space-12x`
    pub x12: f32,
    /// `--cpd-space-16x`
    pub x16: f32,
    /// `--cpd-space-36x`
    pub x36: f32,
    /// `--cpd-space-56x`
    pub x56: f32,
    /// `--cpd-space-0-5x`
    pub x0_5: f32,
    /// `--cpd-space-1x`
    pub x1: f32,
    /// `--cpd-space-1-5x`
    pub x1_5: f32,
    /// `--cpd-space-2x`
    pub x2: f32,
    /// `--cpd-space-3x`
    pub x3: f32,
    /// `--cpd-space-4x`
    pub x4: f32,
    /// `--cpd-space-5x`
    pub x5: f32,
    /// `--cpd-space-7x`
    pub x7: f32,
    /// `--cpd-space-8x`
    pub x8: f32,
    /// `--cpd-space-9x`
    pub x9: f32,
    /// `--cpd-space-13x`
    pub x13: f32,
    /// `--cpd-space-14x`
    pub x14: f32,
    /// `--cpd-space-15x`
    pub x15: f32,
    /// `--cpd-space-20x`
    pub x20: f32,
    /// `--cpd-space-24x`
    pub x24: f32,
    /// `--cpd-space-28x`
    pub x28: f32,
    /// `--cpd-space-32x`
    pub x32: f32,
    /// `--cpd-space-40x`
    pub x40: f32,
    /// `--cpd-space-48x`
    pub x48: f32,
    /// `--cpd-space-64x`
    pub x64: f32,
}

impl Space {
    /// Compound's spacing scale.
    pub const COMPOUND: Self = Self {
        scale: 4.0,
        x0: 0.0,
        x6: 24.0,
        x10: 40.0,
        x11: 44.0,
        x12: 48.0,
        x16: 64.0,
        x36: 144.0,
        x56: 224.0,
        x0_5: 2.0,
        x1: 4.0,
        x1_5: 6.0,
        x2: 8.0,
        x3: 12.0,
        x4: 16.0,
        x5: 20.0,
        x7: 28.0,
        x8: 32.0,
        x9: 36.0,
        x13: 52.0,
        x14: 56.0,
        x15: 60.0,
        x20: 80.0,
        x24: 96.0,
        x28: 112.0,
        x32: 128.0,
        x40: 160.0,
        x48: 192.0,
        x64: 256.0,
    };
}

/// Type scale: sizes in px, line heights (unitless), weights, letter spacing in em
/// (multiply by the font size). From `cpd-common-base.css`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Font {
    /// `--cpd-font-size-body-xs`, px
    pub size_body_xs: f32,
    /// `--cpd-font-size-body-sm`, px
    pub size_body_sm: f32,
    /// `--cpd-font-size-body-md`, px
    pub size_body_md: f32,
    /// `--cpd-font-size-body-lg`, px
    pub size_body_lg: f32,
    /// `--cpd-font-size-heading-sm`, px
    pub size_heading_sm: f32,
    /// `--cpd-font-size-heading-md`, px
    pub size_heading_md: f32,
    /// `--cpd-font-size-heading-lg`, px
    pub size_heading_lg: f32,
    /// `--cpd-font-size-heading-xl`, px
    pub size_heading_xl: f32,
    /// `--cpd-font-size-root`, px
    pub size_root: f32,
    /// `--cpd-font-line-height-minimum`, unitless
    pub line_height_minimum: f32,
    /// `--cpd-font-line-height-tight`, unitless
    pub line_height_tight: f32,
    /// `--cpd-font-line-height-regular`, unitless
    pub line_height_regular: f32,
    /// `--cpd-font-weight-regular`
    pub weight_regular: Weight,
    /// `--cpd-font-weight-medium`
    pub weight_medium: Weight,
    /// `--cpd-font-weight-semibold`
    pub weight_semibold: Weight,
    /// `--cpd-font-letter-spacing-body-xs`, em
    pub letter_spacing_body_xs: f32,
    /// `--cpd-font-letter-spacing-body-sm`, em
    pub letter_spacing_body_sm: f32,
    /// `--cpd-font-letter-spacing-body-md`, em
    pub letter_spacing_body_md: f32,
    /// `--cpd-font-letter-spacing-body-lg`, em
    pub letter_spacing_body_lg: f32,
    /// `--cpd-font-letter-spacing-heading-sm`, em
    pub letter_spacing_heading_sm: f32,
    /// `--cpd-font-letter-spacing-heading-md`, em
    pub letter_spacing_heading_md: f32,
    /// `--cpd-font-letter-spacing-heading-lg`, em
    pub letter_spacing_heading_lg: f32,
    /// `--cpd-font-letter-spacing-heading-xl`, em
    pub letter_spacing_heading_xl: f32,
}

impl Font {
    /// Compound's type scale.
    pub const COMPOUND: Self = Self {
        size_body_xs: 11.0,
        size_body_sm: 13.0,
        size_body_md: 15.0,
        size_body_lg: 17.0,
        size_heading_sm: 20.0,
        size_heading_md: 24.0,
        size_heading_lg: 28.0,
        size_heading_xl: 32.0,
        size_root: 16.0,
        line_height_minimum: 1.0,
        line_height_tight: 1.25,
        line_height_regular: 1.5,
        weight_regular: Weight::Normal,
        weight_medium: Weight::Medium,
        weight_semibold: Weight::Semibold,
        letter_spacing_body_xs: 0.0048,
        letter_spacing_body_sm: -0.0031,
        letter_spacing_body_md: -0.0088,
        letter_spacing_body_lg: -0.0128,
        letter_spacing_heading_sm: -0.0166,
        letter_spacing_heading_md: -0.0195,
        letter_spacing_heading_lg: -0.0209,
        letter_spacing_heading_xl: -0.0216,
    };
}

/// Corner radii in px. Not from Compound (it has no radius tokens): our own scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Radius {
    /// No rounding.
    pub none: f32,
    /// Small (chips, inputs).
    pub sm: f32,
    /// Medium (buttons, cards).
    pub md: f32,
    /// Large (dialogs).
    pub lg: f32,
    /// Extra large.
    pub xl: f32,
    /// Fully round (pills, avatars).
    pub full: f32,
}

impl Radius {
    /// Lattice's default radii.
    pub const DEFAULT: Self = Self {
        none: 0.0,
        sm: 4.0,
        md: 8.0,
        lg: 12.0,
        xl: 16.0,
        full: 9999.0,
    };
}

/// The active theme: colours, spacing, type scale and radii. Widgets read the active
/// value, never constants; a theme overrides any field.
#[derive(Clone, Debug, PartialEq)]
pub struct Tokens {
    /// Colour tokens.
    pub colors: Colors,
    /// Spacing scale.
    pub space: Space,
    /// Type scale.
    pub font: Font,
    /// Corner radii.
    pub radius: Radius,
}

impl Tokens {
    /// Compound light.
    pub const fn light() -> Self {
        Self::with_colors(light::palette())
    }

    /// Compound dark.
    pub const fn dark() -> Self {
        Self::with_colors(dark::palette())
    }

    /// Compound light, high contrast.
    pub const fn light_hc() -> Self {
        Self::with_colors(light_hc::palette())
    }

    /// Compound dark, high contrast.
    pub const fn dark_hc() -> Self {
        Self::with_colors(dark_hc::palette())
    }

    const fn with_colors(colors: Colors) -> Self {
        Self {
            colors,
            space: Space::COMPOUND,
            font: Font::COMPOUND,
            radius: Radius::DEFAULT,
        }
    }
}

impl Default for Tokens {
    fn default() -> Self {
        Self::light()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color::from_rgb8(r, g, b)
    }

    #[test]
    fn light_theme_bg_is_white() {
        assert_eq!(Tokens::light().colors.theme_bg, rgb(255, 255, 255));
    }

    #[test]
    fn dark_theme_bg_matches_css() {
        assert_eq!(Tokens::dark().colors.theme_bg, rgb(0x10, 0x13, 0x17));
    }

    #[test]
    fn get_and_set_roundtrip_by_css_name() {
        let mut colors = Tokens::light().colors;
        let red = rgb(255, 0, 0);
        assert!(colors.set("--cpd-color-theme-bg", red));
        assert_eq!(colors.get("--cpd-color-theme-bg"), Some(red));
        assert_eq!(colors.theme_bg, red);
    }

    #[test]
    fn set_unknown_name_returns_false() {
        let mut colors = Tokens::light().colors;
        let before = colors.clone();
        assert!(!colors.set("--cpd-color-nope", rgb(0, 0, 0)));
        assert_eq!(colors, before);
        assert_eq!(colors.get("--cpd-color-nope"), None);
    }

    #[test]
    fn palettes_differ_between_light_and_dark() {
        assert_ne!(Tokens::light().colors, Tokens::dark().colors);
    }

    #[test]
    fn space_scale_is_4px_and_x2_is_8px() {
        let space = Tokens::default().space;
        assert_eq!(space.scale, 4.0);
        assert_eq!(space.x2, 8.0);
    }

    #[test]
    fn high_contrast_palettes_differ_from_base() {
        assert_ne!(Tokens::light_hc().colors, Tokens::light().colors);
        assert_ne!(Tokens::dark_hc().colors, Tokens::dark().colors);
    }

    #[test]
    fn text_primary_resolves_in_light_and_dark() {
        let light = Tokens::light().colors.text_primary;
        let dark = Tokens::dark().colors.text_primary;
        assert_eq!(light, Tokens::light().colors.gray_1400);
        assert_ne!(light, dark);
    }

    #[test]
    fn semantic_alias_get_matches_field() {
        let colors = Tokens::dark().colors;
        assert_eq!(
            colors.get("--cpd-color-text-primary"),
            Some(colors.text_primary)
        );
        assert_eq!(
            colors.get("--cpd-color-bg-canvas-default"),
            Some(colors.bg_canvas_default)
        );
        assert_eq!(
            colors.get("--cpd-color-bg-canvas-default-level-1"),
            Some(colors.bg_canvas_default_level_1)
        );
    }
}
