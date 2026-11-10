//! Theme tokens (W5.2, D11): a runtime `Tokens` value that widgets read instead of
//! constants, so a theme can override any token. Palettes live in the sibling files.
//!
//! `Colors`, `Space` and `Font` are generated from `@vector-im/compound-design-tokens`
//! 11.3.1 by tools/gen_tokens.py. `Radius` is ours: Compound has no radius tokens.

mod dark;
mod dark_hc;
mod light;
mod light_hc;

use iced::font::Weight;
use iced::{Color, Shadow, Vector};

/// Slots below this index are primitives; the rest are semantic aliases.
const PRIMITIVES: usize = 310;

/// Every Compound colour token, one field per `--cpd-color-*` name (prefix dropped,
/// `-` replaced by `_`): the primitives, and the semantic aliases resolved for the
/// palette (`cpd-common-semantic.css` plus the theme overrides). Themes override a
/// token by its full Compound name with [`Colors::set`], which also updates the
/// semantic aliases of a primitive.
#[derive(Clone)]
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
    /// Bit `i` is set when slot `i` (a semantic alias) was set by name.
    explicit: [u64; 7],
    /// The theme's cascade: `(semantic, primitive)` for each semantic alias that
    /// resolves to a primitive in this theme.
    aliases: &'static [(&'static str, &'static str)],
}

/// Equality and Debug look at the colour values only: the cascade table and the
/// explicit flags record how the colours were set, not what they are.
impl PartialEq for Colors {
    fn eq(&self, other: &Self) -> bool {
        true && self.theme_bg == other.theme_bg
            && self.gray_100 == other.gray_100
            && self.gray_200 == other.gray_200
            && self.gray_300 == other.gray_300
            && self.gray_400 == other.gray_400
            && self.gray_500 == other.gray_500
            && self.gray_600 == other.gray_600
            && self.gray_700 == other.gray_700
            && self.gray_800 == other.gray_800
            && self.gray_900 == other.gray_900
            && self.gray_1000 == other.gray_1000
            && self.gray_1100 == other.gray_1100
            && self.gray_1200 == other.gray_1200
            && self.gray_1300 == other.gray_1300
            && self.gray_1400 == other.gray_1400
            && self.red_100 == other.red_100
            && self.red_200 == other.red_200
            && self.red_300 == other.red_300
            && self.red_400 == other.red_400
            && self.red_500 == other.red_500
            && self.red_600 == other.red_600
            && self.red_700 == other.red_700
            && self.red_800 == other.red_800
            && self.red_900 == other.red_900
            && self.red_1000 == other.red_1000
            && self.red_1100 == other.red_1100
            && self.red_1200 == other.red_1200
            && self.red_1300 == other.red_1300
            && self.red_1400 == other.red_1400
            && self.orange_100 == other.orange_100
            && self.orange_200 == other.orange_200
            && self.orange_300 == other.orange_300
            && self.orange_400 == other.orange_400
            && self.orange_500 == other.orange_500
            && self.orange_600 == other.orange_600
            && self.orange_700 == other.orange_700
            && self.orange_800 == other.orange_800
            && self.orange_900 == other.orange_900
            && self.orange_1000 == other.orange_1000
            && self.orange_1100 == other.orange_1100
            && self.orange_1200 == other.orange_1200
            && self.orange_1300 == other.orange_1300
            && self.orange_1400 == other.orange_1400
            && self.yellow_100 == other.yellow_100
            && self.yellow_200 == other.yellow_200
            && self.yellow_300 == other.yellow_300
            && self.yellow_400 == other.yellow_400
            && self.yellow_500 == other.yellow_500
            && self.yellow_600 == other.yellow_600
            && self.yellow_700 == other.yellow_700
            && self.yellow_800 == other.yellow_800
            && self.yellow_900 == other.yellow_900
            && self.yellow_1000 == other.yellow_1000
            && self.yellow_1100 == other.yellow_1100
            && self.yellow_1200 == other.yellow_1200
            && self.yellow_1300 == other.yellow_1300
            && self.yellow_1400 == other.yellow_1400
            && self.lime_100 == other.lime_100
            && self.lime_200 == other.lime_200
            && self.lime_300 == other.lime_300
            && self.lime_400 == other.lime_400
            && self.lime_500 == other.lime_500
            && self.lime_600 == other.lime_600
            && self.lime_700 == other.lime_700
            && self.lime_800 == other.lime_800
            && self.lime_900 == other.lime_900
            && self.lime_1000 == other.lime_1000
            && self.lime_1100 == other.lime_1100
            && self.lime_1200 == other.lime_1200
            && self.lime_1300 == other.lime_1300
            && self.lime_1400 == other.lime_1400
            && self.green_100 == other.green_100
            && self.green_200 == other.green_200
            && self.green_300 == other.green_300
            && self.green_400 == other.green_400
            && self.green_500 == other.green_500
            && self.green_600 == other.green_600
            && self.green_700 == other.green_700
            && self.green_800 == other.green_800
            && self.green_900 == other.green_900
            && self.green_1000 == other.green_1000
            && self.green_1100 == other.green_1100
            && self.green_1200 == other.green_1200
            && self.green_1300 == other.green_1300
            && self.green_1400 == other.green_1400
            && self.cyan_100 == other.cyan_100
            && self.cyan_200 == other.cyan_200
            && self.cyan_300 == other.cyan_300
            && self.cyan_400 == other.cyan_400
            && self.cyan_500 == other.cyan_500
            && self.cyan_600 == other.cyan_600
            && self.cyan_700 == other.cyan_700
            && self.cyan_800 == other.cyan_800
            && self.cyan_900 == other.cyan_900
            && self.cyan_1000 == other.cyan_1000
            && self.cyan_1100 == other.cyan_1100
            && self.cyan_1200 == other.cyan_1200
            && self.cyan_1300 == other.cyan_1300
            && self.cyan_1400 == other.cyan_1400
            && self.blue_100 == other.blue_100
            && self.blue_200 == other.blue_200
            && self.blue_300 == other.blue_300
            && self.blue_400 == other.blue_400
            && self.blue_500 == other.blue_500
            && self.blue_600 == other.blue_600
            && self.blue_700 == other.blue_700
            && self.blue_800 == other.blue_800
            && self.blue_900 == other.blue_900
            && self.blue_1000 == other.blue_1000
            && self.blue_1100 == other.blue_1100
            && self.blue_1200 == other.blue_1200
            && self.blue_1300 == other.blue_1300
            && self.blue_1400 == other.blue_1400
            && self.purple_100 == other.purple_100
            && self.purple_200 == other.purple_200
            && self.purple_300 == other.purple_300
            && self.purple_400 == other.purple_400
            && self.purple_500 == other.purple_500
            && self.purple_600 == other.purple_600
            && self.purple_700 == other.purple_700
            && self.purple_800 == other.purple_800
            && self.purple_900 == other.purple_900
            && self.purple_1000 == other.purple_1000
            && self.purple_1100 == other.purple_1100
            && self.purple_1200 == other.purple_1200
            && self.purple_1300 == other.purple_1300
            && self.purple_1400 == other.purple_1400
            && self.fuchsia_100 == other.fuchsia_100
            && self.fuchsia_200 == other.fuchsia_200
            && self.fuchsia_300 == other.fuchsia_300
            && self.fuchsia_400 == other.fuchsia_400
            && self.fuchsia_500 == other.fuchsia_500
            && self.fuchsia_600 == other.fuchsia_600
            && self.fuchsia_700 == other.fuchsia_700
            && self.fuchsia_800 == other.fuchsia_800
            && self.fuchsia_900 == other.fuchsia_900
            && self.fuchsia_1000 == other.fuchsia_1000
            && self.fuchsia_1100 == other.fuchsia_1100
            && self.fuchsia_1200 == other.fuchsia_1200
            && self.fuchsia_1300 == other.fuchsia_1300
            && self.fuchsia_1400 == other.fuchsia_1400
            && self.pink_100 == other.pink_100
            && self.pink_200 == other.pink_200
            && self.pink_300 == other.pink_300
            && self.pink_400 == other.pink_400
            && self.pink_500 == other.pink_500
            && self.pink_600 == other.pink_600
            && self.pink_700 == other.pink_700
            && self.pink_800 == other.pink_800
            && self.pink_900 == other.pink_900
            && self.pink_1000 == other.pink_1000
            && self.pink_1100 == other.pink_1100
            && self.pink_1200 == other.pink_1200
            && self.pink_1300 == other.pink_1300
            && self.pink_1400 == other.pink_1400
            && self.alpha_gray_100 == other.alpha_gray_100
            && self.alpha_gray_200 == other.alpha_gray_200
            && self.alpha_gray_300 == other.alpha_gray_300
            && self.alpha_gray_400 == other.alpha_gray_400
            && self.alpha_gray_500 == other.alpha_gray_500
            && self.alpha_gray_600 == other.alpha_gray_600
            && self.alpha_gray_700 == other.alpha_gray_700
            && self.alpha_gray_800 == other.alpha_gray_800
            && self.alpha_gray_900 == other.alpha_gray_900
            && self.alpha_gray_1000 == other.alpha_gray_1000
            && self.alpha_gray_1100 == other.alpha_gray_1100
            && self.alpha_gray_1200 == other.alpha_gray_1200
            && self.alpha_gray_1300 == other.alpha_gray_1300
            && self.alpha_gray_1400 == other.alpha_gray_1400
            && self.alpha_red_100 == other.alpha_red_100
            && self.alpha_red_200 == other.alpha_red_200
            && self.alpha_red_300 == other.alpha_red_300
            && self.alpha_red_400 == other.alpha_red_400
            && self.alpha_red_500 == other.alpha_red_500
            && self.alpha_red_600 == other.alpha_red_600
            && self.alpha_red_700 == other.alpha_red_700
            && self.alpha_red_800 == other.alpha_red_800
            && self.alpha_red_900 == other.alpha_red_900
            && self.alpha_red_1000 == other.alpha_red_1000
            && self.alpha_red_1100 == other.alpha_red_1100
            && self.alpha_red_1200 == other.alpha_red_1200
            && self.alpha_red_1300 == other.alpha_red_1300
            && self.alpha_red_1400 == other.alpha_red_1400
            && self.alpha_orange_100 == other.alpha_orange_100
            && self.alpha_orange_200 == other.alpha_orange_200
            && self.alpha_orange_300 == other.alpha_orange_300
            && self.alpha_orange_400 == other.alpha_orange_400
            && self.alpha_orange_500 == other.alpha_orange_500
            && self.alpha_orange_600 == other.alpha_orange_600
            && self.alpha_orange_700 == other.alpha_orange_700
            && self.alpha_orange_800 == other.alpha_orange_800
            && self.alpha_orange_900 == other.alpha_orange_900
            && self.alpha_orange_1000 == other.alpha_orange_1000
            && self.alpha_orange_1100 == other.alpha_orange_1100
            && self.alpha_orange_1200 == other.alpha_orange_1200
            && self.alpha_orange_1300 == other.alpha_orange_1300
            && self.alpha_orange_1400 == other.alpha_orange_1400
            && self.alpha_yellow_100 == other.alpha_yellow_100
            && self.alpha_yellow_200 == other.alpha_yellow_200
            && self.alpha_yellow_300 == other.alpha_yellow_300
            && self.alpha_yellow_400 == other.alpha_yellow_400
            && self.alpha_yellow_500 == other.alpha_yellow_500
            && self.alpha_yellow_600 == other.alpha_yellow_600
            && self.alpha_yellow_700 == other.alpha_yellow_700
            && self.alpha_yellow_800 == other.alpha_yellow_800
            && self.alpha_yellow_900 == other.alpha_yellow_900
            && self.alpha_yellow_1000 == other.alpha_yellow_1000
            && self.alpha_yellow_1100 == other.alpha_yellow_1100
            && self.alpha_yellow_1200 == other.alpha_yellow_1200
            && self.alpha_yellow_1300 == other.alpha_yellow_1300
            && self.alpha_yellow_1400 == other.alpha_yellow_1400
            && self.alpha_lime_100 == other.alpha_lime_100
            && self.alpha_lime_200 == other.alpha_lime_200
            && self.alpha_lime_300 == other.alpha_lime_300
            && self.alpha_lime_400 == other.alpha_lime_400
            && self.alpha_lime_500 == other.alpha_lime_500
            && self.alpha_lime_600 == other.alpha_lime_600
            && self.alpha_lime_700 == other.alpha_lime_700
            && self.alpha_lime_800 == other.alpha_lime_800
            && self.alpha_lime_900 == other.alpha_lime_900
            && self.alpha_lime_1000 == other.alpha_lime_1000
            && self.alpha_lime_1100 == other.alpha_lime_1100
            && self.alpha_lime_1200 == other.alpha_lime_1200
            && self.alpha_lime_1300 == other.alpha_lime_1300
            && self.alpha_lime_1400 == other.alpha_lime_1400
            && self.alpha_green_100 == other.alpha_green_100
            && self.alpha_green_200 == other.alpha_green_200
            && self.alpha_green_300 == other.alpha_green_300
            && self.alpha_green_400 == other.alpha_green_400
            && self.alpha_green_500 == other.alpha_green_500
            && self.alpha_green_600 == other.alpha_green_600
            && self.alpha_green_700 == other.alpha_green_700
            && self.alpha_green_800 == other.alpha_green_800
            && self.alpha_green_900 == other.alpha_green_900
            && self.alpha_green_1000 == other.alpha_green_1000
            && self.alpha_green_1100 == other.alpha_green_1100
            && self.alpha_green_1200 == other.alpha_green_1200
            && self.alpha_green_1300 == other.alpha_green_1300
            && self.alpha_green_1400 == other.alpha_green_1400
            && self.alpha_cyan_100 == other.alpha_cyan_100
            && self.alpha_cyan_200 == other.alpha_cyan_200
            && self.alpha_cyan_300 == other.alpha_cyan_300
            && self.alpha_cyan_400 == other.alpha_cyan_400
            && self.alpha_cyan_500 == other.alpha_cyan_500
            && self.alpha_cyan_600 == other.alpha_cyan_600
            && self.alpha_cyan_700 == other.alpha_cyan_700
            && self.alpha_cyan_800 == other.alpha_cyan_800
            && self.alpha_cyan_900 == other.alpha_cyan_900
            && self.alpha_cyan_1000 == other.alpha_cyan_1000
            && self.alpha_cyan_1100 == other.alpha_cyan_1100
            && self.alpha_cyan_1200 == other.alpha_cyan_1200
            && self.alpha_cyan_1300 == other.alpha_cyan_1300
            && self.alpha_cyan_1400 == other.alpha_cyan_1400
            && self.alpha_blue_100 == other.alpha_blue_100
            && self.alpha_blue_200 == other.alpha_blue_200
            && self.alpha_blue_300 == other.alpha_blue_300
            && self.alpha_blue_400 == other.alpha_blue_400
            && self.alpha_blue_500 == other.alpha_blue_500
            && self.alpha_blue_600 == other.alpha_blue_600
            && self.alpha_blue_700 == other.alpha_blue_700
            && self.alpha_blue_800 == other.alpha_blue_800
            && self.alpha_blue_900 == other.alpha_blue_900
            && self.alpha_blue_1000 == other.alpha_blue_1000
            && self.alpha_blue_1100 == other.alpha_blue_1100
            && self.alpha_blue_1200 == other.alpha_blue_1200
            && self.alpha_blue_1300 == other.alpha_blue_1300
            && self.alpha_blue_1400 == other.alpha_blue_1400
            && self.alpha_purple_100 == other.alpha_purple_100
            && self.alpha_purple_200 == other.alpha_purple_200
            && self.alpha_purple_300 == other.alpha_purple_300
            && self.alpha_purple_400 == other.alpha_purple_400
            && self.alpha_purple_500 == other.alpha_purple_500
            && self.alpha_purple_600 == other.alpha_purple_600
            && self.alpha_purple_700 == other.alpha_purple_700
            && self.alpha_purple_800 == other.alpha_purple_800
            && self.alpha_purple_900 == other.alpha_purple_900
            && self.alpha_purple_1000 == other.alpha_purple_1000
            && self.alpha_purple_1100 == other.alpha_purple_1100
            && self.alpha_purple_1200 == other.alpha_purple_1200
            && self.alpha_purple_1300 == other.alpha_purple_1300
            && self.alpha_purple_1400 == other.alpha_purple_1400
            && self.alpha_fuchsia_100 == other.alpha_fuchsia_100
            && self.alpha_fuchsia_200 == other.alpha_fuchsia_200
            && self.alpha_fuchsia_300 == other.alpha_fuchsia_300
            && self.alpha_fuchsia_400 == other.alpha_fuchsia_400
            && self.alpha_fuchsia_500 == other.alpha_fuchsia_500
            && self.alpha_fuchsia_600 == other.alpha_fuchsia_600
            && self.alpha_fuchsia_700 == other.alpha_fuchsia_700
            && self.alpha_fuchsia_800 == other.alpha_fuchsia_800
            && self.alpha_fuchsia_900 == other.alpha_fuchsia_900
            && self.alpha_fuchsia_1000 == other.alpha_fuchsia_1000
            && self.alpha_fuchsia_1100 == other.alpha_fuchsia_1100
            && self.alpha_fuchsia_1200 == other.alpha_fuchsia_1200
            && self.alpha_fuchsia_1300 == other.alpha_fuchsia_1300
            && self.alpha_fuchsia_1400 == other.alpha_fuchsia_1400
            && self.alpha_pink_100 == other.alpha_pink_100
            && self.alpha_pink_200 == other.alpha_pink_200
            && self.alpha_pink_300 == other.alpha_pink_300
            && self.alpha_pink_400 == other.alpha_pink_400
            && self.alpha_pink_500 == other.alpha_pink_500
            && self.alpha_pink_600 == other.alpha_pink_600
            && self.alpha_pink_700 == other.alpha_pink_700
            && self.alpha_pink_800 == other.alpha_pink_800
            && self.alpha_pink_900 == other.alpha_pink_900
            && self.alpha_pink_1000 == other.alpha_pink_1000
            && self.alpha_pink_1100 == other.alpha_pink_1100
            && self.alpha_pink_1200 == other.alpha_pink_1200
            && self.alpha_pink_1300 == other.alpha_pink_1300
            && self.alpha_pink_1400 == other.alpha_pink_1400
            && self.transparent == other.transparent
            && self.text_primary == other.text_primary
            && self.text_secondary == other.text_secondary
            && self.text_disabled == other.text_disabled
            && self.text_action_primary == other.text_action_primary
            && self.text_action_accent == other.text_action_accent
            && self.text_action_success == other.text_action_success
            && self.text_link_external == other.text_link_external
            && self.text_critical_primary == other.text_critical_primary
            && self.text_success_primary == other.text_success_primary
            && self.text_info_primary == other.text_info_primary
            && self.text_on_solid_primary == other.text_on_solid_primary
            && self.text_decorative_1 == other.text_decorative_1
            && self.text_decorative_2 == other.text_decorative_2
            && self.text_decorative_3 == other.text_decorative_3
            && self.text_decorative_4 == other.text_decorative_4
            && self.text_decorative_5 == other.text_decorative_5
            && self.text_decorative_6 == other.text_decorative_6
            && self.text_badge_accent == other.text_badge_accent
            && self.text_badge_info == other.text_badge_info
            && self.text_warning_primary == other.text_warning_primary
            && self.bg_subtle_primary == other.bg_subtle_primary
            && self.bg_subtle_secondary == other.bg_subtle_secondary
            && self.bg_subtle_tertiary == other.bg_subtle_tertiary
            && self.bg_canvas_default == other.bg_canvas_default
            && self.bg_canvas_disabled == other.bg_canvas_disabled
            && self.bg_action_primary_rest == other.bg_action_primary_rest
            && self.bg_action_primary_hovered == other.bg_action_primary_hovered
            && self.bg_action_primary_pressed == other.bg_action_primary_pressed
            && self.bg_action_primary_disabled == other.bg_action_primary_disabled
            && self.bg_action_secondary_rest == other.bg_action_secondary_rest
            && self.bg_action_secondary_hovered == other.bg_action_secondary_hovered
            && self.bg_action_secondary_pressed == other.bg_action_secondary_pressed
            && self.bg_action_tertiary_rest == other.bg_action_tertiary_rest
            && self.bg_action_tertiary_hovered == other.bg_action_tertiary_hovered
            && self.bg_action_tertiary_selected == other.bg_action_tertiary_selected
            && self.bg_critical_primary == other.bg_critical_primary
            && self.bg_critical_hovered == other.bg_critical_hovered
            && self.bg_critical_subtle == other.bg_critical_subtle
            && self.bg_critical_subtle_hovered == other.bg_critical_subtle_hovered
            && self.bg_success_subtle == other.bg_success_subtle
            && self.bg_success_rest == other.bg_success_rest
            && self.bg_success_hovered == other.bg_success_hovered
            && self.bg_success_pressed == other.bg_success_pressed
            && self.bg_info_subtle == other.bg_info_subtle
            && self.bg_decorative_1 == other.bg_decorative_1
            && self.bg_decorative_2 == other.bg_decorative_2
            && self.bg_decorative_3 == other.bg_decorative_3
            && self.bg_decorative_4 == other.bg_decorative_4
            && self.bg_decorative_5 == other.bg_decorative_5
            && self.bg_decorative_6 == other.bg_decorative_6
            && self.bg_accent_rest == other.bg_accent_rest
            && self.bg_accent_hovered == other.bg_accent_hovered
            && self.bg_accent_pressed == other.bg_accent_pressed
            && self.bg_accent_selected == other.bg_accent_selected
            && self.bg_accent_subtle == other.bg_accent_subtle
            && self.bg_badge_accent == other.bg_badge_accent
            && self.bg_badge_info == other.bg_badge_info
            && self.bg_badge_default == other.bg_badge_default
            && self.bg_badge_primary == other.bg_badge_primary
            && self.bg_badge_secondary == other.bg_badge_secondary
            && self.bg_badge_critical == other.bg_badge_critical
            && self.border_disabled == other.border_disabled
            && self.border_focused == other.border_focused
            && self.border_interactive_primary == other.border_interactive_primary
            && self.border_interactive_secondary == other.border_interactive_secondary
            && self.border_interactive_hovered == other.border_interactive_hovered
            && self.border_interactive_pressed == other.border_interactive_pressed
            && self.border_critical_primary == other.border_critical_primary
            && self.border_critical_hovered == other.border_critical_hovered
            && self.border_critical_subtle == other.border_critical_subtle
            && self.border_success_subtle == other.border_success_subtle
            && self.border_success_primary == other.border_success_primary
            && self.border_info_subtle == other.border_info_subtle
            && self.border_accent_subtle == other.border_accent_subtle
            && self.border_accent_primary == other.border_accent_primary
            && self.icon_primary == other.icon_primary
            && self.icon_secondary == other.icon_secondary
            && self.icon_tertiary == other.icon_tertiary
            && self.icon_quaternary == other.icon_quaternary
            && self.icon_disabled == other.icon_disabled
            && self.icon_primary_alpha == other.icon_primary_alpha
            && self.icon_secondary_alpha == other.icon_secondary_alpha
            && self.icon_tertiary_alpha == other.icon_tertiary_alpha
            && self.icon_quaternary_alpha == other.icon_quaternary_alpha
            && self.icon_accent_tertiary == other.icon_accent_tertiary
            && self.icon_accent_primary == other.icon_accent_primary
            && self.icon_critical_primary == other.icon_critical_primary
            && self.icon_success_primary == other.icon_success_primary
            && self.icon_info_primary == other.icon_info_primary
            && self.icon_on_solid_primary == other.icon_on_solid_primary
            && self.icon_warning_primary == other.icon_warning_primary
            && self.gradient_subtle_stop1 == other.gradient_subtle_stop1
            && self.gradient_subtle_stop2 == other.gradient_subtle_stop2
            && self.gradient_subtle_stop3 == other.gradient_subtle_stop3
            && self.gradient_subtle_stop4 == other.gradient_subtle_stop4
            && self.gradient_subtle_stop5 == other.gradient_subtle_stop5
            && self.gradient_subtle_stop6 == other.gradient_subtle_stop6
            && self.gradient_info_stop1 == other.gradient_info_stop1
            && self.gradient_info_stop2 == other.gradient_info_stop2
            && self.gradient_critical_stop1 == other.gradient_critical_stop1
            && self.gradient_critical_stop2 == other.gradient_critical_stop2
            && self.separator_primary == other.separator_primary
            && self.separator_secondary == other.separator_secondary
            && self.bg_canvas_default_level_1 == other.bg_canvas_default_level_1
            && self.bg_subtle_secondary_level_0 == other.bg_subtle_secondary_level_0
            && self.gradient_action_stop1 == other.gradient_action_stop1
            && self.gradient_action_stop2 == other.gradient_action_stop2
            && self.gradient_action_stop3 == other.gradient_action_stop3
            && self.gradient_action_stop4 == other.gradient_action_stop4
    }
}

impl std::fmt::Debug for Colors {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Colors")
            .field("theme_bg", &self.theme_bg)
            .field("gray_100", &self.gray_100)
            .field("gray_200", &self.gray_200)
            .field("gray_300", &self.gray_300)
            .field("gray_400", &self.gray_400)
            .field("gray_500", &self.gray_500)
            .field("gray_600", &self.gray_600)
            .field("gray_700", &self.gray_700)
            .field("gray_800", &self.gray_800)
            .field("gray_900", &self.gray_900)
            .field("gray_1000", &self.gray_1000)
            .field("gray_1100", &self.gray_1100)
            .field("gray_1200", &self.gray_1200)
            .field("gray_1300", &self.gray_1300)
            .field("gray_1400", &self.gray_1400)
            .field("red_100", &self.red_100)
            .field("red_200", &self.red_200)
            .field("red_300", &self.red_300)
            .field("red_400", &self.red_400)
            .field("red_500", &self.red_500)
            .field("red_600", &self.red_600)
            .field("red_700", &self.red_700)
            .field("red_800", &self.red_800)
            .field("red_900", &self.red_900)
            .field("red_1000", &self.red_1000)
            .field("red_1100", &self.red_1100)
            .field("red_1200", &self.red_1200)
            .field("red_1300", &self.red_1300)
            .field("red_1400", &self.red_1400)
            .field("orange_100", &self.orange_100)
            .field("orange_200", &self.orange_200)
            .field("orange_300", &self.orange_300)
            .field("orange_400", &self.orange_400)
            .field("orange_500", &self.orange_500)
            .field("orange_600", &self.orange_600)
            .field("orange_700", &self.orange_700)
            .field("orange_800", &self.orange_800)
            .field("orange_900", &self.orange_900)
            .field("orange_1000", &self.orange_1000)
            .field("orange_1100", &self.orange_1100)
            .field("orange_1200", &self.orange_1200)
            .field("orange_1300", &self.orange_1300)
            .field("orange_1400", &self.orange_1400)
            .field("yellow_100", &self.yellow_100)
            .field("yellow_200", &self.yellow_200)
            .field("yellow_300", &self.yellow_300)
            .field("yellow_400", &self.yellow_400)
            .field("yellow_500", &self.yellow_500)
            .field("yellow_600", &self.yellow_600)
            .field("yellow_700", &self.yellow_700)
            .field("yellow_800", &self.yellow_800)
            .field("yellow_900", &self.yellow_900)
            .field("yellow_1000", &self.yellow_1000)
            .field("yellow_1100", &self.yellow_1100)
            .field("yellow_1200", &self.yellow_1200)
            .field("yellow_1300", &self.yellow_1300)
            .field("yellow_1400", &self.yellow_1400)
            .field("lime_100", &self.lime_100)
            .field("lime_200", &self.lime_200)
            .field("lime_300", &self.lime_300)
            .field("lime_400", &self.lime_400)
            .field("lime_500", &self.lime_500)
            .field("lime_600", &self.lime_600)
            .field("lime_700", &self.lime_700)
            .field("lime_800", &self.lime_800)
            .field("lime_900", &self.lime_900)
            .field("lime_1000", &self.lime_1000)
            .field("lime_1100", &self.lime_1100)
            .field("lime_1200", &self.lime_1200)
            .field("lime_1300", &self.lime_1300)
            .field("lime_1400", &self.lime_1400)
            .field("green_100", &self.green_100)
            .field("green_200", &self.green_200)
            .field("green_300", &self.green_300)
            .field("green_400", &self.green_400)
            .field("green_500", &self.green_500)
            .field("green_600", &self.green_600)
            .field("green_700", &self.green_700)
            .field("green_800", &self.green_800)
            .field("green_900", &self.green_900)
            .field("green_1000", &self.green_1000)
            .field("green_1100", &self.green_1100)
            .field("green_1200", &self.green_1200)
            .field("green_1300", &self.green_1300)
            .field("green_1400", &self.green_1400)
            .field("cyan_100", &self.cyan_100)
            .field("cyan_200", &self.cyan_200)
            .field("cyan_300", &self.cyan_300)
            .field("cyan_400", &self.cyan_400)
            .field("cyan_500", &self.cyan_500)
            .field("cyan_600", &self.cyan_600)
            .field("cyan_700", &self.cyan_700)
            .field("cyan_800", &self.cyan_800)
            .field("cyan_900", &self.cyan_900)
            .field("cyan_1000", &self.cyan_1000)
            .field("cyan_1100", &self.cyan_1100)
            .field("cyan_1200", &self.cyan_1200)
            .field("cyan_1300", &self.cyan_1300)
            .field("cyan_1400", &self.cyan_1400)
            .field("blue_100", &self.blue_100)
            .field("blue_200", &self.blue_200)
            .field("blue_300", &self.blue_300)
            .field("blue_400", &self.blue_400)
            .field("blue_500", &self.blue_500)
            .field("blue_600", &self.blue_600)
            .field("blue_700", &self.blue_700)
            .field("blue_800", &self.blue_800)
            .field("blue_900", &self.blue_900)
            .field("blue_1000", &self.blue_1000)
            .field("blue_1100", &self.blue_1100)
            .field("blue_1200", &self.blue_1200)
            .field("blue_1300", &self.blue_1300)
            .field("blue_1400", &self.blue_1400)
            .field("purple_100", &self.purple_100)
            .field("purple_200", &self.purple_200)
            .field("purple_300", &self.purple_300)
            .field("purple_400", &self.purple_400)
            .field("purple_500", &self.purple_500)
            .field("purple_600", &self.purple_600)
            .field("purple_700", &self.purple_700)
            .field("purple_800", &self.purple_800)
            .field("purple_900", &self.purple_900)
            .field("purple_1000", &self.purple_1000)
            .field("purple_1100", &self.purple_1100)
            .field("purple_1200", &self.purple_1200)
            .field("purple_1300", &self.purple_1300)
            .field("purple_1400", &self.purple_1400)
            .field("fuchsia_100", &self.fuchsia_100)
            .field("fuchsia_200", &self.fuchsia_200)
            .field("fuchsia_300", &self.fuchsia_300)
            .field("fuchsia_400", &self.fuchsia_400)
            .field("fuchsia_500", &self.fuchsia_500)
            .field("fuchsia_600", &self.fuchsia_600)
            .field("fuchsia_700", &self.fuchsia_700)
            .field("fuchsia_800", &self.fuchsia_800)
            .field("fuchsia_900", &self.fuchsia_900)
            .field("fuchsia_1000", &self.fuchsia_1000)
            .field("fuchsia_1100", &self.fuchsia_1100)
            .field("fuchsia_1200", &self.fuchsia_1200)
            .field("fuchsia_1300", &self.fuchsia_1300)
            .field("fuchsia_1400", &self.fuchsia_1400)
            .field("pink_100", &self.pink_100)
            .field("pink_200", &self.pink_200)
            .field("pink_300", &self.pink_300)
            .field("pink_400", &self.pink_400)
            .field("pink_500", &self.pink_500)
            .field("pink_600", &self.pink_600)
            .field("pink_700", &self.pink_700)
            .field("pink_800", &self.pink_800)
            .field("pink_900", &self.pink_900)
            .field("pink_1000", &self.pink_1000)
            .field("pink_1100", &self.pink_1100)
            .field("pink_1200", &self.pink_1200)
            .field("pink_1300", &self.pink_1300)
            .field("pink_1400", &self.pink_1400)
            .field("alpha_gray_100", &self.alpha_gray_100)
            .field("alpha_gray_200", &self.alpha_gray_200)
            .field("alpha_gray_300", &self.alpha_gray_300)
            .field("alpha_gray_400", &self.alpha_gray_400)
            .field("alpha_gray_500", &self.alpha_gray_500)
            .field("alpha_gray_600", &self.alpha_gray_600)
            .field("alpha_gray_700", &self.alpha_gray_700)
            .field("alpha_gray_800", &self.alpha_gray_800)
            .field("alpha_gray_900", &self.alpha_gray_900)
            .field("alpha_gray_1000", &self.alpha_gray_1000)
            .field("alpha_gray_1100", &self.alpha_gray_1100)
            .field("alpha_gray_1200", &self.alpha_gray_1200)
            .field("alpha_gray_1300", &self.alpha_gray_1300)
            .field("alpha_gray_1400", &self.alpha_gray_1400)
            .field("alpha_red_100", &self.alpha_red_100)
            .field("alpha_red_200", &self.alpha_red_200)
            .field("alpha_red_300", &self.alpha_red_300)
            .field("alpha_red_400", &self.alpha_red_400)
            .field("alpha_red_500", &self.alpha_red_500)
            .field("alpha_red_600", &self.alpha_red_600)
            .field("alpha_red_700", &self.alpha_red_700)
            .field("alpha_red_800", &self.alpha_red_800)
            .field("alpha_red_900", &self.alpha_red_900)
            .field("alpha_red_1000", &self.alpha_red_1000)
            .field("alpha_red_1100", &self.alpha_red_1100)
            .field("alpha_red_1200", &self.alpha_red_1200)
            .field("alpha_red_1300", &self.alpha_red_1300)
            .field("alpha_red_1400", &self.alpha_red_1400)
            .field("alpha_orange_100", &self.alpha_orange_100)
            .field("alpha_orange_200", &self.alpha_orange_200)
            .field("alpha_orange_300", &self.alpha_orange_300)
            .field("alpha_orange_400", &self.alpha_orange_400)
            .field("alpha_orange_500", &self.alpha_orange_500)
            .field("alpha_orange_600", &self.alpha_orange_600)
            .field("alpha_orange_700", &self.alpha_orange_700)
            .field("alpha_orange_800", &self.alpha_orange_800)
            .field("alpha_orange_900", &self.alpha_orange_900)
            .field("alpha_orange_1000", &self.alpha_orange_1000)
            .field("alpha_orange_1100", &self.alpha_orange_1100)
            .field("alpha_orange_1200", &self.alpha_orange_1200)
            .field("alpha_orange_1300", &self.alpha_orange_1300)
            .field("alpha_orange_1400", &self.alpha_orange_1400)
            .field("alpha_yellow_100", &self.alpha_yellow_100)
            .field("alpha_yellow_200", &self.alpha_yellow_200)
            .field("alpha_yellow_300", &self.alpha_yellow_300)
            .field("alpha_yellow_400", &self.alpha_yellow_400)
            .field("alpha_yellow_500", &self.alpha_yellow_500)
            .field("alpha_yellow_600", &self.alpha_yellow_600)
            .field("alpha_yellow_700", &self.alpha_yellow_700)
            .field("alpha_yellow_800", &self.alpha_yellow_800)
            .field("alpha_yellow_900", &self.alpha_yellow_900)
            .field("alpha_yellow_1000", &self.alpha_yellow_1000)
            .field("alpha_yellow_1100", &self.alpha_yellow_1100)
            .field("alpha_yellow_1200", &self.alpha_yellow_1200)
            .field("alpha_yellow_1300", &self.alpha_yellow_1300)
            .field("alpha_yellow_1400", &self.alpha_yellow_1400)
            .field("alpha_lime_100", &self.alpha_lime_100)
            .field("alpha_lime_200", &self.alpha_lime_200)
            .field("alpha_lime_300", &self.alpha_lime_300)
            .field("alpha_lime_400", &self.alpha_lime_400)
            .field("alpha_lime_500", &self.alpha_lime_500)
            .field("alpha_lime_600", &self.alpha_lime_600)
            .field("alpha_lime_700", &self.alpha_lime_700)
            .field("alpha_lime_800", &self.alpha_lime_800)
            .field("alpha_lime_900", &self.alpha_lime_900)
            .field("alpha_lime_1000", &self.alpha_lime_1000)
            .field("alpha_lime_1100", &self.alpha_lime_1100)
            .field("alpha_lime_1200", &self.alpha_lime_1200)
            .field("alpha_lime_1300", &self.alpha_lime_1300)
            .field("alpha_lime_1400", &self.alpha_lime_1400)
            .field("alpha_green_100", &self.alpha_green_100)
            .field("alpha_green_200", &self.alpha_green_200)
            .field("alpha_green_300", &self.alpha_green_300)
            .field("alpha_green_400", &self.alpha_green_400)
            .field("alpha_green_500", &self.alpha_green_500)
            .field("alpha_green_600", &self.alpha_green_600)
            .field("alpha_green_700", &self.alpha_green_700)
            .field("alpha_green_800", &self.alpha_green_800)
            .field("alpha_green_900", &self.alpha_green_900)
            .field("alpha_green_1000", &self.alpha_green_1000)
            .field("alpha_green_1100", &self.alpha_green_1100)
            .field("alpha_green_1200", &self.alpha_green_1200)
            .field("alpha_green_1300", &self.alpha_green_1300)
            .field("alpha_green_1400", &self.alpha_green_1400)
            .field("alpha_cyan_100", &self.alpha_cyan_100)
            .field("alpha_cyan_200", &self.alpha_cyan_200)
            .field("alpha_cyan_300", &self.alpha_cyan_300)
            .field("alpha_cyan_400", &self.alpha_cyan_400)
            .field("alpha_cyan_500", &self.alpha_cyan_500)
            .field("alpha_cyan_600", &self.alpha_cyan_600)
            .field("alpha_cyan_700", &self.alpha_cyan_700)
            .field("alpha_cyan_800", &self.alpha_cyan_800)
            .field("alpha_cyan_900", &self.alpha_cyan_900)
            .field("alpha_cyan_1000", &self.alpha_cyan_1000)
            .field("alpha_cyan_1100", &self.alpha_cyan_1100)
            .field("alpha_cyan_1200", &self.alpha_cyan_1200)
            .field("alpha_cyan_1300", &self.alpha_cyan_1300)
            .field("alpha_cyan_1400", &self.alpha_cyan_1400)
            .field("alpha_blue_100", &self.alpha_blue_100)
            .field("alpha_blue_200", &self.alpha_blue_200)
            .field("alpha_blue_300", &self.alpha_blue_300)
            .field("alpha_blue_400", &self.alpha_blue_400)
            .field("alpha_blue_500", &self.alpha_blue_500)
            .field("alpha_blue_600", &self.alpha_blue_600)
            .field("alpha_blue_700", &self.alpha_blue_700)
            .field("alpha_blue_800", &self.alpha_blue_800)
            .field("alpha_blue_900", &self.alpha_blue_900)
            .field("alpha_blue_1000", &self.alpha_blue_1000)
            .field("alpha_blue_1100", &self.alpha_blue_1100)
            .field("alpha_blue_1200", &self.alpha_blue_1200)
            .field("alpha_blue_1300", &self.alpha_blue_1300)
            .field("alpha_blue_1400", &self.alpha_blue_1400)
            .field("alpha_purple_100", &self.alpha_purple_100)
            .field("alpha_purple_200", &self.alpha_purple_200)
            .field("alpha_purple_300", &self.alpha_purple_300)
            .field("alpha_purple_400", &self.alpha_purple_400)
            .field("alpha_purple_500", &self.alpha_purple_500)
            .field("alpha_purple_600", &self.alpha_purple_600)
            .field("alpha_purple_700", &self.alpha_purple_700)
            .field("alpha_purple_800", &self.alpha_purple_800)
            .field("alpha_purple_900", &self.alpha_purple_900)
            .field("alpha_purple_1000", &self.alpha_purple_1000)
            .field("alpha_purple_1100", &self.alpha_purple_1100)
            .field("alpha_purple_1200", &self.alpha_purple_1200)
            .field("alpha_purple_1300", &self.alpha_purple_1300)
            .field("alpha_purple_1400", &self.alpha_purple_1400)
            .field("alpha_fuchsia_100", &self.alpha_fuchsia_100)
            .field("alpha_fuchsia_200", &self.alpha_fuchsia_200)
            .field("alpha_fuchsia_300", &self.alpha_fuchsia_300)
            .field("alpha_fuchsia_400", &self.alpha_fuchsia_400)
            .field("alpha_fuchsia_500", &self.alpha_fuchsia_500)
            .field("alpha_fuchsia_600", &self.alpha_fuchsia_600)
            .field("alpha_fuchsia_700", &self.alpha_fuchsia_700)
            .field("alpha_fuchsia_800", &self.alpha_fuchsia_800)
            .field("alpha_fuchsia_900", &self.alpha_fuchsia_900)
            .field("alpha_fuchsia_1000", &self.alpha_fuchsia_1000)
            .field("alpha_fuchsia_1100", &self.alpha_fuchsia_1100)
            .field("alpha_fuchsia_1200", &self.alpha_fuchsia_1200)
            .field("alpha_fuchsia_1300", &self.alpha_fuchsia_1300)
            .field("alpha_fuchsia_1400", &self.alpha_fuchsia_1400)
            .field("alpha_pink_100", &self.alpha_pink_100)
            .field("alpha_pink_200", &self.alpha_pink_200)
            .field("alpha_pink_300", &self.alpha_pink_300)
            .field("alpha_pink_400", &self.alpha_pink_400)
            .field("alpha_pink_500", &self.alpha_pink_500)
            .field("alpha_pink_600", &self.alpha_pink_600)
            .field("alpha_pink_700", &self.alpha_pink_700)
            .field("alpha_pink_800", &self.alpha_pink_800)
            .field("alpha_pink_900", &self.alpha_pink_900)
            .field("alpha_pink_1000", &self.alpha_pink_1000)
            .field("alpha_pink_1100", &self.alpha_pink_1100)
            .field("alpha_pink_1200", &self.alpha_pink_1200)
            .field("alpha_pink_1300", &self.alpha_pink_1300)
            .field("alpha_pink_1400", &self.alpha_pink_1400)
            .field("transparent", &self.transparent)
            .field("text_primary", &self.text_primary)
            .field("text_secondary", &self.text_secondary)
            .field("text_disabled", &self.text_disabled)
            .field("text_action_primary", &self.text_action_primary)
            .field("text_action_accent", &self.text_action_accent)
            .field("text_action_success", &self.text_action_success)
            .field("text_link_external", &self.text_link_external)
            .field("text_critical_primary", &self.text_critical_primary)
            .field("text_success_primary", &self.text_success_primary)
            .field("text_info_primary", &self.text_info_primary)
            .field("text_on_solid_primary", &self.text_on_solid_primary)
            .field("text_decorative_1", &self.text_decorative_1)
            .field("text_decorative_2", &self.text_decorative_2)
            .field("text_decorative_3", &self.text_decorative_3)
            .field("text_decorative_4", &self.text_decorative_4)
            .field("text_decorative_5", &self.text_decorative_5)
            .field("text_decorative_6", &self.text_decorative_6)
            .field("text_badge_accent", &self.text_badge_accent)
            .field("text_badge_info", &self.text_badge_info)
            .field("text_warning_primary", &self.text_warning_primary)
            .field("bg_subtle_primary", &self.bg_subtle_primary)
            .field("bg_subtle_secondary", &self.bg_subtle_secondary)
            .field("bg_subtle_tertiary", &self.bg_subtle_tertiary)
            .field("bg_canvas_default", &self.bg_canvas_default)
            .field("bg_canvas_disabled", &self.bg_canvas_disabled)
            .field("bg_action_primary_rest", &self.bg_action_primary_rest)
            .field("bg_action_primary_hovered", &self.bg_action_primary_hovered)
            .field("bg_action_primary_pressed", &self.bg_action_primary_pressed)
            .field(
                "bg_action_primary_disabled",
                &self.bg_action_primary_disabled,
            )
            .field("bg_action_secondary_rest", &self.bg_action_secondary_rest)
            .field(
                "bg_action_secondary_hovered",
                &self.bg_action_secondary_hovered,
            )
            .field(
                "bg_action_secondary_pressed",
                &self.bg_action_secondary_pressed,
            )
            .field("bg_action_tertiary_rest", &self.bg_action_tertiary_rest)
            .field(
                "bg_action_tertiary_hovered",
                &self.bg_action_tertiary_hovered,
            )
            .field(
                "bg_action_tertiary_selected",
                &self.bg_action_tertiary_selected,
            )
            .field("bg_critical_primary", &self.bg_critical_primary)
            .field("bg_critical_hovered", &self.bg_critical_hovered)
            .field("bg_critical_subtle", &self.bg_critical_subtle)
            .field(
                "bg_critical_subtle_hovered",
                &self.bg_critical_subtle_hovered,
            )
            .field("bg_success_subtle", &self.bg_success_subtle)
            .field("bg_success_rest", &self.bg_success_rest)
            .field("bg_success_hovered", &self.bg_success_hovered)
            .field("bg_success_pressed", &self.bg_success_pressed)
            .field("bg_info_subtle", &self.bg_info_subtle)
            .field("bg_decorative_1", &self.bg_decorative_1)
            .field("bg_decorative_2", &self.bg_decorative_2)
            .field("bg_decorative_3", &self.bg_decorative_3)
            .field("bg_decorative_4", &self.bg_decorative_4)
            .field("bg_decorative_5", &self.bg_decorative_5)
            .field("bg_decorative_6", &self.bg_decorative_6)
            .field("bg_accent_rest", &self.bg_accent_rest)
            .field("bg_accent_hovered", &self.bg_accent_hovered)
            .field("bg_accent_pressed", &self.bg_accent_pressed)
            .field("bg_accent_selected", &self.bg_accent_selected)
            .field("bg_accent_subtle", &self.bg_accent_subtle)
            .field("bg_badge_accent", &self.bg_badge_accent)
            .field("bg_badge_info", &self.bg_badge_info)
            .field("bg_badge_default", &self.bg_badge_default)
            .field("bg_badge_primary", &self.bg_badge_primary)
            .field("bg_badge_secondary", &self.bg_badge_secondary)
            .field("bg_badge_critical", &self.bg_badge_critical)
            .field("border_disabled", &self.border_disabled)
            .field("border_focused", &self.border_focused)
            .field(
                "border_interactive_primary",
                &self.border_interactive_primary,
            )
            .field(
                "border_interactive_secondary",
                &self.border_interactive_secondary,
            )
            .field(
                "border_interactive_hovered",
                &self.border_interactive_hovered,
            )
            .field(
                "border_interactive_pressed",
                &self.border_interactive_pressed,
            )
            .field("border_critical_primary", &self.border_critical_primary)
            .field("border_critical_hovered", &self.border_critical_hovered)
            .field("border_critical_subtle", &self.border_critical_subtle)
            .field("border_success_subtle", &self.border_success_subtle)
            .field("border_success_primary", &self.border_success_primary)
            .field("border_info_subtle", &self.border_info_subtle)
            .field("border_accent_subtle", &self.border_accent_subtle)
            .field("border_accent_primary", &self.border_accent_primary)
            .field("icon_primary", &self.icon_primary)
            .field("icon_secondary", &self.icon_secondary)
            .field("icon_tertiary", &self.icon_tertiary)
            .field("icon_quaternary", &self.icon_quaternary)
            .field("icon_disabled", &self.icon_disabled)
            .field("icon_primary_alpha", &self.icon_primary_alpha)
            .field("icon_secondary_alpha", &self.icon_secondary_alpha)
            .field("icon_tertiary_alpha", &self.icon_tertiary_alpha)
            .field("icon_quaternary_alpha", &self.icon_quaternary_alpha)
            .field("icon_accent_tertiary", &self.icon_accent_tertiary)
            .field("icon_accent_primary", &self.icon_accent_primary)
            .field("icon_critical_primary", &self.icon_critical_primary)
            .field("icon_success_primary", &self.icon_success_primary)
            .field("icon_info_primary", &self.icon_info_primary)
            .field("icon_on_solid_primary", &self.icon_on_solid_primary)
            .field("icon_warning_primary", &self.icon_warning_primary)
            .field("gradient_subtle_stop1", &self.gradient_subtle_stop1)
            .field("gradient_subtle_stop2", &self.gradient_subtle_stop2)
            .field("gradient_subtle_stop3", &self.gradient_subtle_stop3)
            .field("gradient_subtle_stop4", &self.gradient_subtle_stop4)
            .field("gradient_subtle_stop5", &self.gradient_subtle_stop5)
            .field("gradient_subtle_stop6", &self.gradient_subtle_stop6)
            .field("gradient_info_stop1", &self.gradient_info_stop1)
            .field("gradient_info_stop2", &self.gradient_info_stop2)
            .field("gradient_critical_stop1", &self.gradient_critical_stop1)
            .field("gradient_critical_stop2", &self.gradient_critical_stop2)
            .field("separator_primary", &self.separator_primary)
            .field("separator_secondary", &self.separator_secondary)
            .field("bg_canvas_default_level_1", &self.bg_canvas_default_level_1)
            .field(
                "bg_subtle_secondary_level_0",
                &self.bg_subtle_secondary_level_0,
            )
            .field("gradient_action_stop1", &self.gradient_action_stop1)
            .field("gradient_action_stop2", &self.gradient_action_stop2)
            .field("gradient_action_stop3", &self.gradient_action_stop3)
            .field("gradient_action_stop4", &self.gradient_action_stop4)
            .finish_non_exhaustive()
    }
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

    /// The slot of a token by its full CSS name, with its index (primitives first).
    fn slot(&mut self, css_name: &str) -> Option<(usize, &mut Color)> {
        Some(match css_name {
            "--cpd-color-theme-bg" => (0, &mut self.theme_bg),
            "--cpd-color-gray-100" => (1, &mut self.gray_100),
            "--cpd-color-gray-200" => (2, &mut self.gray_200),
            "--cpd-color-gray-300" => (3, &mut self.gray_300),
            "--cpd-color-gray-400" => (4, &mut self.gray_400),
            "--cpd-color-gray-500" => (5, &mut self.gray_500),
            "--cpd-color-gray-600" => (6, &mut self.gray_600),
            "--cpd-color-gray-700" => (7, &mut self.gray_700),
            "--cpd-color-gray-800" => (8, &mut self.gray_800),
            "--cpd-color-gray-900" => (9, &mut self.gray_900),
            "--cpd-color-gray-1000" => (10, &mut self.gray_1000),
            "--cpd-color-gray-1100" => (11, &mut self.gray_1100),
            "--cpd-color-gray-1200" => (12, &mut self.gray_1200),
            "--cpd-color-gray-1300" => (13, &mut self.gray_1300),
            "--cpd-color-gray-1400" => (14, &mut self.gray_1400),
            "--cpd-color-red-100" => (15, &mut self.red_100),
            "--cpd-color-red-200" => (16, &mut self.red_200),
            "--cpd-color-red-300" => (17, &mut self.red_300),
            "--cpd-color-red-400" => (18, &mut self.red_400),
            "--cpd-color-red-500" => (19, &mut self.red_500),
            "--cpd-color-red-600" => (20, &mut self.red_600),
            "--cpd-color-red-700" => (21, &mut self.red_700),
            "--cpd-color-red-800" => (22, &mut self.red_800),
            "--cpd-color-red-900" => (23, &mut self.red_900),
            "--cpd-color-red-1000" => (24, &mut self.red_1000),
            "--cpd-color-red-1100" => (25, &mut self.red_1100),
            "--cpd-color-red-1200" => (26, &mut self.red_1200),
            "--cpd-color-red-1300" => (27, &mut self.red_1300),
            "--cpd-color-red-1400" => (28, &mut self.red_1400),
            "--cpd-color-orange-100" => (29, &mut self.orange_100),
            "--cpd-color-orange-200" => (30, &mut self.orange_200),
            "--cpd-color-orange-300" => (31, &mut self.orange_300),
            "--cpd-color-orange-400" => (32, &mut self.orange_400),
            "--cpd-color-orange-500" => (33, &mut self.orange_500),
            "--cpd-color-orange-600" => (34, &mut self.orange_600),
            "--cpd-color-orange-700" => (35, &mut self.orange_700),
            "--cpd-color-orange-800" => (36, &mut self.orange_800),
            "--cpd-color-orange-900" => (37, &mut self.orange_900),
            "--cpd-color-orange-1000" => (38, &mut self.orange_1000),
            "--cpd-color-orange-1100" => (39, &mut self.orange_1100),
            "--cpd-color-orange-1200" => (40, &mut self.orange_1200),
            "--cpd-color-orange-1300" => (41, &mut self.orange_1300),
            "--cpd-color-orange-1400" => (42, &mut self.orange_1400),
            "--cpd-color-yellow-100" => (43, &mut self.yellow_100),
            "--cpd-color-yellow-200" => (44, &mut self.yellow_200),
            "--cpd-color-yellow-300" => (45, &mut self.yellow_300),
            "--cpd-color-yellow-400" => (46, &mut self.yellow_400),
            "--cpd-color-yellow-500" => (47, &mut self.yellow_500),
            "--cpd-color-yellow-600" => (48, &mut self.yellow_600),
            "--cpd-color-yellow-700" => (49, &mut self.yellow_700),
            "--cpd-color-yellow-800" => (50, &mut self.yellow_800),
            "--cpd-color-yellow-900" => (51, &mut self.yellow_900),
            "--cpd-color-yellow-1000" => (52, &mut self.yellow_1000),
            "--cpd-color-yellow-1100" => (53, &mut self.yellow_1100),
            "--cpd-color-yellow-1200" => (54, &mut self.yellow_1200),
            "--cpd-color-yellow-1300" => (55, &mut self.yellow_1300),
            "--cpd-color-yellow-1400" => (56, &mut self.yellow_1400),
            "--cpd-color-lime-100" => (57, &mut self.lime_100),
            "--cpd-color-lime-200" => (58, &mut self.lime_200),
            "--cpd-color-lime-300" => (59, &mut self.lime_300),
            "--cpd-color-lime-400" => (60, &mut self.lime_400),
            "--cpd-color-lime-500" => (61, &mut self.lime_500),
            "--cpd-color-lime-600" => (62, &mut self.lime_600),
            "--cpd-color-lime-700" => (63, &mut self.lime_700),
            "--cpd-color-lime-800" => (64, &mut self.lime_800),
            "--cpd-color-lime-900" => (65, &mut self.lime_900),
            "--cpd-color-lime-1000" => (66, &mut self.lime_1000),
            "--cpd-color-lime-1100" => (67, &mut self.lime_1100),
            "--cpd-color-lime-1200" => (68, &mut self.lime_1200),
            "--cpd-color-lime-1300" => (69, &mut self.lime_1300),
            "--cpd-color-lime-1400" => (70, &mut self.lime_1400),
            "--cpd-color-green-100" => (71, &mut self.green_100),
            "--cpd-color-green-200" => (72, &mut self.green_200),
            "--cpd-color-green-300" => (73, &mut self.green_300),
            "--cpd-color-green-400" => (74, &mut self.green_400),
            "--cpd-color-green-500" => (75, &mut self.green_500),
            "--cpd-color-green-600" => (76, &mut self.green_600),
            "--cpd-color-green-700" => (77, &mut self.green_700),
            "--cpd-color-green-800" => (78, &mut self.green_800),
            "--cpd-color-green-900" => (79, &mut self.green_900),
            "--cpd-color-green-1000" => (80, &mut self.green_1000),
            "--cpd-color-green-1100" => (81, &mut self.green_1100),
            "--cpd-color-green-1200" => (82, &mut self.green_1200),
            "--cpd-color-green-1300" => (83, &mut self.green_1300),
            "--cpd-color-green-1400" => (84, &mut self.green_1400),
            "--cpd-color-cyan-100" => (85, &mut self.cyan_100),
            "--cpd-color-cyan-200" => (86, &mut self.cyan_200),
            "--cpd-color-cyan-300" => (87, &mut self.cyan_300),
            "--cpd-color-cyan-400" => (88, &mut self.cyan_400),
            "--cpd-color-cyan-500" => (89, &mut self.cyan_500),
            "--cpd-color-cyan-600" => (90, &mut self.cyan_600),
            "--cpd-color-cyan-700" => (91, &mut self.cyan_700),
            "--cpd-color-cyan-800" => (92, &mut self.cyan_800),
            "--cpd-color-cyan-900" => (93, &mut self.cyan_900),
            "--cpd-color-cyan-1000" => (94, &mut self.cyan_1000),
            "--cpd-color-cyan-1100" => (95, &mut self.cyan_1100),
            "--cpd-color-cyan-1200" => (96, &mut self.cyan_1200),
            "--cpd-color-cyan-1300" => (97, &mut self.cyan_1300),
            "--cpd-color-cyan-1400" => (98, &mut self.cyan_1400),
            "--cpd-color-blue-100" => (99, &mut self.blue_100),
            "--cpd-color-blue-200" => (100, &mut self.blue_200),
            "--cpd-color-blue-300" => (101, &mut self.blue_300),
            "--cpd-color-blue-400" => (102, &mut self.blue_400),
            "--cpd-color-blue-500" => (103, &mut self.blue_500),
            "--cpd-color-blue-600" => (104, &mut self.blue_600),
            "--cpd-color-blue-700" => (105, &mut self.blue_700),
            "--cpd-color-blue-800" => (106, &mut self.blue_800),
            "--cpd-color-blue-900" => (107, &mut self.blue_900),
            "--cpd-color-blue-1000" => (108, &mut self.blue_1000),
            "--cpd-color-blue-1100" => (109, &mut self.blue_1100),
            "--cpd-color-blue-1200" => (110, &mut self.blue_1200),
            "--cpd-color-blue-1300" => (111, &mut self.blue_1300),
            "--cpd-color-blue-1400" => (112, &mut self.blue_1400),
            "--cpd-color-purple-100" => (113, &mut self.purple_100),
            "--cpd-color-purple-200" => (114, &mut self.purple_200),
            "--cpd-color-purple-300" => (115, &mut self.purple_300),
            "--cpd-color-purple-400" => (116, &mut self.purple_400),
            "--cpd-color-purple-500" => (117, &mut self.purple_500),
            "--cpd-color-purple-600" => (118, &mut self.purple_600),
            "--cpd-color-purple-700" => (119, &mut self.purple_700),
            "--cpd-color-purple-800" => (120, &mut self.purple_800),
            "--cpd-color-purple-900" => (121, &mut self.purple_900),
            "--cpd-color-purple-1000" => (122, &mut self.purple_1000),
            "--cpd-color-purple-1100" => (123, &mut self.purple_1100),
            "--cpd-color-purple-1200" => (124, &mut self.purple_1200),
            "--cpd-color-purple-1300" => (125, &mut self.purple_1300),
            "--cpd-color-purple-1400" => (126, &mut self.purple_1400),
            "--cpd-color-fuchsia-100" => (127, &mut self.fuchsia_100),
            "--cpd-color-fuchsia-200" => (128, &mut self.fuchsia_200),
            "--cpd-color-fuchsia-300" => (129, &mut self.fuchsia_300),
            "--cpd-color-fuchsia-400" => (130, &mut self.fuchsia_400),
            "--cpd-color-fuchsia-500" => (131, &mut self.fuchsia_500),
            "--cpd-color-fuchsia-600" => (132, &mut self.fuchsia_600),
            "--cpd-color-fuchsia-700" => (133, &mut self.fuchsia_700),
            "--cpd-color-fuchsia-800" => (134, &mut self.fuchsia_800),
            "--cpd-color-fuchsia-900" => (135, &mut self.fuchsia_900),
            "--cpd-color-fuchsia-1000" => (136, &mut self.fuchsia_1000),
            "--cpd-color-fuchsia-1100" => (137, &mut self.fuchsia_1100),
            "--cpd-color-fuchsia-1200" => (138, &mut self.fuchsia_1200),
            "--cpd-color-fuchsia-1300" => (139, &mut self.fuchsia_1300),
            "--cpd-color-fuchsia-1400" => (140, &mut self.fuchsia_1400),
            "--cpd-color-pink-100" => (141, &mut self.pink_100),
            "--cpd-color-pink-200" => (142, &mut self.pink_200),
            "--cpd-color-pink-300" => (143, &mut self.pink_300),
            "--cpd-color-pink-400" => (144, &mut self.pink_400),
            "--cpd-color-pink-500" => (145, &mut self.pink_500),
            "--cpd-color-pink-600" => (146, &mut self.pink_600),
            "--cpd-color-pink-700" => (147, &mut self.pink_700),
            "--cpd-color-pink-800" => (148, &mut self.pink_800),
            "--cpd-color-pink-900" => (149, &mut self.pink_900),
            "--cpd-color-pink-1000" => (150, &mut self.pink_1000),
            "--cpd-color-pink-1100" => (151, &mut self.pink_1100),
            "--cpd-color-pink-1200" => (152, &mut self.pink_1200),
            "--cpd-color-pink-1300" => (153, &mut self.pink_1300),
            "--cpd-color-pink-1400" => (154, &mut self.pink_1400),
            "--cpd-color-alpha-gray-100" => (155, &mut self.alpha_gray_100),
            "--cpd-color-alpha-gray-200" => (156, &mut self.alpha_gray_200),
            "--cpd-color-alpha-gray-300" => (157, &mut self.alpha_gray_300),
            "--cpd-color-alpha-gray-400" => (158, &mut self.alpha_gray_400),
            "--cpd-color-alpha-gray-500" => (159, &mut self.alpha_gray_500),
            "--cpd-color-alpha-gray-600" => (160, &mut self.alpha_gray_600),
            "--cpd-color-alpha-gray-700" => (161, &mut self.alpha_gray_700),
            "--cpd-color-alpha-gray-800" => (162, &mut self.alpha_gray_800),
            "--cpd-color-alpha-gray-900" => (163, &mut self.alpha_gray_900),
            "--cpd-color-alpha-gray-1000" => (164, &mut self.alpha_gray_1000),
            "--cpd-color-alpha-gray-1100" => (165, &mut self.alpha_gray_1100),
            "--cpd-color-alpha-gray-1200" => (166, &mut self.alpha_gray_1200),
            "--cpd-color-alpha-gray-1300" => (167, &mut self.alpha_gray_1300),
            "--cpd-color-alpha-gray-1400" => (168, &mut self.alpha_gray_1400),
            "--cpd-color-alpha-red-100" => (169, &mut self.alpha_red_100),
            "--cpd-color-alpha-red-200" => (170, &mut self.alpha_red_200),
            "--cpd-color-alpha-red-300" => (171, &mut self.alpha_red_300),
            "--cpd-color-alpha-red-400" => (172, &mut self.alpha_red_400),
            "--cpd-color-alpha-red-500" => (173, &mut self.alpha_red_500),
            "--cpd-color-alpha-red-600" => (174, &mut self.alpha_red_600),
            "--cpd-color-alpha-red-700" => (175, &mut self.alpha_red_700),
            "--cpd-color-alpha-red-800" => (176, &mut self.alpha_red_800),
            "--cpd-color-alpha-red-900" => (177, &mut self.alpha_red_900),
            "--cpd-color-alpha-red-1000" => (178, &mut self.alpha_red_1000),
            "--cpd-color-alpha-red-1100" => (179, &mut self.alpha_red_1100),
            "--cpd-color-alpha-red-1200" => (180, &mut self.alpha_red_1200),
            "--cpd-color-alpha-red-1300" => (181, &mut self.alpha_red_1300),
            "--cpd-color-alpha-red-1400" => (182, &mut self.alpha_red_1400),
            "--cpd-color-alpha-orange-100" => (183, &mut self.alpha_orange_100),
            "--cpd-color-alpha-orange-200" => (184, &mut self.alpha_orange_200),
            "--cpd-color-alpha-orange-300" => (185, &mut self.alpha_orange_300),
            "--cpd-color-alpha-orange-400" => (186, &mut self.alpha_orange_400),
            "--cpd-color-alpha-orange-500" => (187, &mut self.alpha_orange_500),
            "--cpd-color-alpha-orange-600" => (188, &mut self.alpha_orange_600),
            "--cpd-color-alpha-orange-700" => (189, &mut self.alpha_orange_700),
            "--cpd-color-alpha-orange-800" => (190, &mut self.alpha_orange_800),
            "--cpd-color-alpha-orange-900" => (191, &mut self.alpha_orange_900),
            "--cpd-color-alpha-orange-1000" => (192, &mut self.alpha_orange_1000),
            "--cpd-color-alpha-orange-1100" => (193, &mut self.alpha_orange_1100),
            "--cpd-color-alpha-orange-1200" => (194, &mut self.alpha_orange_1200),
            "--cpd-color-alpha-orange-1300" => (195, &mut self.alpha_orange_1300),
            "--cpd-color-alpha-orange-1400" => (196, &mut self.alpha_orange_1400),
            "--cpd-color-alpha-yellow-100" => (197, &mut self.alpha_yellow_100),
            "--cpd-color-alpha-yellow-200" => (198, &mut self.alpha_yellow_200),
            "--cpd-color-alpha-yellow-300" => (199, &mut self.alpha_yellow_300),
            "--cpd-color-alpha-yellow-400" => (200, &mut self.alpha_yellow_400),
            "--cpd-color-alpha-yellow-500" => (201, &mut self.alpha_yellow_500),
            "--cpd-color-alpha-yellow-600" => (202, &mut self.alpha_yellow_600),
            "--cpd-color-alpha-yellow-700" => (203, &mut self.alpha_yellow_700),
            "--cpd-color-alpha-yellow-800" => (204, &mut self.alpha_yellow_800),
            "--cpd-color-alpha-yellow-900" => (205, &mut self.alpha_yellow_900),
            "--cpd-color-alpha-yellow-1000" => (206, &mut self.alpha_yellow_1000),
            "--cpd-color-alpha-yellow-1100" => (207, &mut self.alpha_yellow_1100),
            "--cpd-color-alpha-yellow-1200" => (208, &mut self.alpha_yellow_1200),
            "--cpd-color-alpha-yellow-1300" => (209, &mut self.alpha_yellow_1300),
            "--cpd-color-alpha-yellow-1400" => (210, &mut self.alpha_yellow_1400),
            "--cpd-color-alpha-lime-100" => (211, &mut self.alpha_lime_100),
            "--cpd-color-alpha-lime-200" => (212, &mut self.alpha_lime_200),
            "--cpd-color-alpha-lime-300" => (213, &mut self.alpha_lime_300),
            "--cpd-color-alpha-lime-400" => (214, &mut self.alpha_lime_400),
            "--cpd-color-alpha-lime-500" => (215, &mut self.alpha_lime_500),
            "--cpd-color-alpha-lime-600" => (216, &mut self.alpha_lime_600),
            "--cpd-color-alpha-lime-700" => (217, &mut self.alpha_lime_700),
            "--cpd-color-alpha-lime-800" => (218, &mut self.alpha_lime_800),
            "--cpd-color-alpha-lime-900" => (219, &mut self.alpha_lime_900),
            "--cpd-color-alpha-lime-1000" => (220, &mut self.alpha_lime_1000),
            "--cpd-color-alpha-lime-1100" => (221, &mut self.alpha_lime_1100),
            "--cpd-color-alpha-lime-1200" => (222, &mut self.alpha_lime_1200),
            "--cpd-color-alpha-lime-1300" => (223, &mut self.alpha_lime_1300),
            "--cpd-color-alpha-lime-1400" => (224, &mut self.alpha_lime_1400),
            "--cpd-color-alpha-green-100" => (225, &mut self.alpha_green_100),
            "--cpd-color-alpha-green-200" => (226, &mut self.alpha_green_200),
            "--cpd-color-alpha-green-300" => (227, &mut self.alpha_green_300),
            "--cpd-color-alpha-green-400" => (228, &mut self.alpha_green_400),
            "--cpd-color-alpha-green-500" => (229, &mut self.alpha_green_500),
            "--cpd-color-alpha-green-600" => (230, &mut self.alpha_green_600),
            "--cpd-color-alpha-green-700" => (231, &mut self.alpha_green_700),
            "--cpd-color-alpha-green-800" => (232, &mut self.alpha_green_800),
            "--cpd-color-alpha-green-900" => (233, &mut self.alpha_green_900),
            "--cpd-color-alpha-green-1000" => (234, &mut self.alpha_green_1000),
            "--cpd-color-alpha-green-1100" => (235, &mut self.alpha_green_1100),
            "--cpd-color-alpha-green-1200" => (236, &mut self.alpha_green_1200),
            "--cpd-color-alpha-green-1300" => (237, &mut self.alpha_green_1300),
            "--cpd-color-alpha-green-1400" => (238, &mut self.alpha_green_1400),
            "--cpd-color-alpha-cyan-100" => (239, &mut self.alpha_cyan_100),
            "--cpd-color-alpha-cyan-200" => (240, &mut self.alpha_cyan_200),
            "--cpd-color-alpha-cyan-300" => (241, &mut self.alpha_cyan_300),
            "--cpd-color-alpha-cyan-400" => (242, &mut self.alpha_cyan_400),
            "--cpd-color-alpha-cyan-500" => (243, &mut self.alpha_cyan_500),
            "--cpd-color-alpha-cyan-600" => (244, &mut self.alpha_cyan_600),
            "--cpd-color-alpha-cyan-700" => (245, &mut self.alpha_cyan_700),
            "--cpd-color-alpha-cyan-800" => (246, &mut self.alpha_cyan_800),
            "--cpd-color-alpha-cyan-900" => (247, &mut self.alpha_cyan_900),
            "--cpd-color-alpha-cyan-1000" => (248, &mut self.alpha_cyan_1000),
            "--cpd-color-alpha-cyan-1100" => (249, &mut self.alpha_cyan_1100),
            "--cpd-color-alpha-cyan-1200" => (250, &mut self.alpha_cyan_1200),
            "--cpd-color-alpha-cyan-1300" => (251, &mut self.alpha_cyan_1300),
            "--cpd-color-alpha-cyan-1400" => (252, &mut self.alpha_cyan_1400),
            "--cpd-color-alpha-blue-100" => (253, &mut self.alpha_blue_100),
            "--cpd-color-alpha-blue-200" => (254, &mut self.alpha_blue_200),
            "--cpd-color-alpha-blue-300" => (255, &mut self.alpha_blue_300),
            "--cpd-color-alpha-blue-400" => (256, &mut self.alpha_blue_400),
            "--cpd-color-alpha-blue-500" => (257, &mut self.alpha_blue_500),
            "--cpd-color-alpha-blue-600" => (258, &mut self.alpha_blue_600),
            "--cpd-color-alpha-blue-700" => (259, &mut self.alpha_blue_700),
            "--cpd-color-alpha-blue-800" => (260, &mut self.alpha_blue_800),
            "--cpd-color-alpha-blue-900" => (261, &mut self.alpha_blue_900),
            "--cpd-color-alpha-blue-1000" => (262, &mut self.alpha_blue_1000),
            "--cpd-color-alpha-blue-1100" => (263, &mut self.alpha_blue_1100),
            "--cpd-color-alpha-blue-1200" => (264, &mut self.alpha_blue_1200),
            "--cpd-color-alpha-blue-1300" => (265, &mut self.alpha_blue_1300),
            "--cpd-color-alpha-blue-1400" => (266, &mut self.alpha_blue_1400),
            "--cpd-color-alpha-purple-100" => (267, &mut self.alpha_purple_100),
            "--cpd-color-alpha-purple-200" => (268, &mut self.alpha_purple_200),
            "--cpd-color-alpha-purple-300" => (269, &mut self.alpha_purple_300),
            "--cpd-color-alpha-purple-400" => (270, &mut self.alpha_purple_400),
            "--cpd-color-alpha-purple-500" => (271, &mut self.alpha_purple_500),
            "--cpd-color-alpha-purple-600" => (272, &mut self.alpha_purple_600),
            "--cpd-color-alpha-purple-700" => (273, &mut self.alpha_purple_700),
            "--cpd-color-alpha-purple-800" => (274, &mut self.alpha_purple_800),
            "--cpd-color-alpha-purple-900" => (275, &mut self.alpha_purple_900),
            "--cpd-color-alpha-purple-1000" => (276, &mut self.alpha_purple_1000),
            "--cpd-color-alpha-purple-1100" => (277, &mut self.alpha_purple_1100),
            "--cpd-color-alpha-purple-1200" => (278, &mut self.alpha_purple_1200),
            "--cpd-color-alpha-purple-1300" => (279, &mut self.alpha_purple_1300),
            "--cpd-color-alpha-purple-1400" => (280, &mut self.alpha_purple_1400),
            "--cpd-color-alpha-fuchsia-100" => (281, &mut self.alpha_fuchsia_100),
            "--cpd-color-alpha-fuchsia-200" => (282, &mut self.alpha_fuchsia_200),
            "--cpd-color-alpha-fuchsia-300" => (283, &mut self.alpha_fuchsia_300),
            "--cpd-color-alpha-fuchsia-400" => (284, &mut self.alpha_fuchsia_400),
            "--cpd-color-alpha-fuchsia-500" => (285, &mut self.alpha_fuchsia_500),
            "--cpd-color-alpha-fuchsia-600" => (286, &mut self.alpha_fuchsia_600),
            "--cpd-color-alpha-fuchsia-700" => (287, &mut self.alpha_fuchsia_700),
            "--cpd-color-alpha-fuchsia-800" => (288, &mut self.alpha_fuchsia_800),
            "--cpd-color-alpha-fuchsia-900" => (289, &mut self.alpha_fuchsia_900),
            "--cpd-color-alpha-fuchsia-1000" => (290, &mut self.alpha_fuchsia_1000),
            "--cpd-color-alpha-fuchsia-1100" => (291, &mut self.alpha_fuchsia_1100),
            "--cpd-color-alpha-fuchsia-1200" => (292, &mut self.alpha_fuchsia_1200),
            "--cpd-color-alpha-fuchsia-1300" => (293, &mut self.alpha_fuchsia_1300),
            "--cpd-color-alpha-fuchsia-1400" => (294, &mut self.alpha_fuchsia_1400),
            "--cpd-color-alpha-pink-100" => (295, &mut self.alpha_pink_100),
            "--cpd-color-alpha-pink-200" => (296, &mut self.alpha_pink_200),
            "--cpd-color-alpha-pink-300" => (297, &mut self.alpha_pink_300),
            "--cpd-color-alpha-pink-400" => (298, &mut self.alpha_pink_400),
            "--cpd-color-alpha-pink-500" => (299, &mut self.alpha_pink_500),
            "--cpd-color-alpha-pink-600" => (300, &mut self.alpha_pink_600),
            "--cpd-color-alpha-pink-700" => (301, &mut self.alpha_pink_700),
            "--cpd-color-alpha-pink-800" => (302, &mut self.alpha_pink_800),
            "--cpd-color-alpha-pink-900" => (303, &mut self.alpha_pink_900),
            "--cpd-color-alpha-pink-1000" => (304, &mut self.alpha_pink_1000),
            "--cpd-color-alpha-pink-1100" => (305, &mut self.alpha_pink_1100),
            "--cpd-color-alpha-pink-1200" => (306, &mut self.alpha_pink_1200),
            "--cpd-color-alpha-pink-1300" => (307, &mut self.alpha_pink_1300),
            "--cpd-color-alpha-pink-1400" => (308, &mut self.alpha_pink_1400),
            "--cpd-color-transparent" => (309, &mut self.transparent),
            "--cpd-color-text-primary" => (310, &mut self.text_primary),
            "--cpd-color-text-secondary" => (311, &mut self.text_secondary),
            "--cpd-color-text-disabled" => (312, &mut self.text_disabled),
            "--cpd-color-text-action-primary" => (313, &mut self.text_action_primary),
            "--cpd-color-text-action-accent" => (314, &mut self.text_action_accent),
            "--cpd-color-text-action-success" => (315, &mut self.text_action_success),
            "--cpd-color-text-link-external" => (316, &mut self.text_link_external),
            "--cpd-color-text-critical-primary" => (317, &mut self.text_critical_primary),
            "--cpd-color-text-success-primary" => (318, &mut self.text_success_primary),
            "--cpd-color-text-info-primary" => (319, &mut self.text_info_primary),
            "--cpd-color-text-on-solid-primary" => (320, &mut self.text_on_solid_primary),
            "--cpd-color-text-decorative-1" => (321, &mut self.text_decorative_1),
            "--cpd-color-text-decorative-2" => (322, &mut self.text_decorative_2),
            "--cpd-color-text-decorative-3" => (323, &mut self.text_decorative_3),
            "--cpd-color-text-decorative-4" => (324, &mut self.text_decorative_4),
            "--cpd-color-text-decorative-5" => (325, &mut self.text_decorative_5),
            "--cpd-color-text-decorative-6" => (326, &mut self.text_decorative_6),
            "--cpd-color-text-badge-accent" => (327, &mut self.text_badge_accent),
            "--cpd-color-text-badge-info" => (328, &mut self.text_badge_info),
            "--cpd-color-text-warning-primary" => (329, &mut self.text_warning_primary),
            "--cpd-color-bg-subtle-primary" => (330, &mut self.bg_subtle_primary),
            "--cpd-color-bg-subtle-secondary" => (331, &mut self.bg_subtle_secondary),
            "--cpd-color-bg-subtle-tertiary" => (332, &mut self.bg_subtle_tertiary),
            "--cpd-color-bg-canvas-default" => (333, &mut self.bg_canvas_default),
            "--cpd-color-bg-canvas-disabled" => (334, &mut self.bg_canvas_disabled),
            "--cpd-color-bg-action-primary-rest" => (335, &mut self.bg_action_primary_rest),
            "--cpd-color-bg-action-primary-hovered" => (336, &mut self.bg_action_primary_hovered),
            "--cpd-color-bg-action-primary-pressed" => (337, &mut self.bg_action_primary_pressed),
            "--cpd-color-bg-action-primary-disabled" => (338, &mut self.bg_action_primary_disabled),
            "--cpd-color-bg-action-secondary-rest" => (339, &mut self.bg_action_secondary_rest),
            "--cpd-color-bg-action-secondary-hovered" => {
                (340, &mut self.bg_action_secondary_hovered)
            }
            "--cpd-color-bg-action-secondary-pressed" => {
                (341, &mut self.bg_action_secondary_pressed)
            }
            "--cpd-color-bg-action-tertiary-rest" => (342, &mut self.bg_action_tertiary_rest),
            "--cpd-color-bg-action-tertiary-hovered" => (343, &mut self.bg_action_tertiary_hovered),
            "--cpd-color-bg-action-tertiary-selected" => {
                (344, &mut self.bg_action_tertiary_selected)
            }
            "--cpd-color-bg-critical-primary" => (345, &mut self.bg_critical_primary),
            "--cpd-color-bg-critical-hovered" => (346, &mut self.bg_critical_hovered),
            "--cpd-color-bg-critical-subtle" => (347, &mut self.bg_critical_subtle),
            "--cpd-color-bg-critical-subtle-hovered" => (348, &mut self.bg_critical_subtle_hovered),
            "--cpd-color-bg-success-subtle" => (349, &mut self.bg_success_subtle),
            "--cpd-color-bg-success-rest" => (350, &mut self.bg_success_rest),
            "--cpd-color-bg-success-hovered" => (351, &mut self.bg_success_hovered),
            "--cpd-color-bg-success-pressed" => (352, &mut self.bg_success_pressed),
            "--cpd-color-bg-info-subtle" => (353, &mut self.bg_info_subtle),
            "--cpd-color-bg-decorative-1" => (354, &mut self.bg_decorative_1),
            "--cpd-color-bg-decorative-2" => (355, &mut self.bg_decorative_2),
            "--cpd-color-bg-decorative-3" => (356, &mut self.bg_decorative_3),
            "--cpd-color-bg-decorative-4" => (357, &mut self.bg_decorative_4),
            "--cpd-color-bg-decorative-5" => (358, &mut self.bg_decorative_5),
            "--cpd-color-bg-decorative-6" => (359, &mut self.bg_decorative_6),
            "--cpd-color-bg-accent-rest" => (360, &mut self.bg_accent_rest),
            "--cpd-color-bg-accent-hovered" => (361, &mut self.bg_accent_hovered),
            "--cpd-color-bg-accent-pressed" => (362, &mut self.bg_accent_pressed),
            "--cpd-color-bg-accent-selected" => (363, &mut self.bg_accent_selected),
            "--cpd-color-bg-accent-subtle" => (364, &mut self.bg_accent_subtle),
            "--cpd-color-bg-badge-accent" => (365, &mut self.bg_badge_accent),
            "--cpd-color-bg-badge-info" => (366, &mut self.bg_badge_info),
            "--cpd-color-bg-badge-default" => (367, &mut self.bg_badge_default),
            "--cpd-color-bg-badge-primary" => (368, &mut self.bg_badge_primary),
            "--cpd-color-bg-badge-secondary" => (369, &mut self.bg_badge_secondary),
            "--cpd-color-bg-badge-critical" => (370, &mut self.bg_badge_critical),
            "--cpd-color-border-disabled" => (371, &mut self.border_disabled),
            "--cpd-color-border-focused" => (372, &mut self.border_focused),
            "--cpd-color-border-interactive-primary" => (373, &mut self.border_interactive_primary),
            "--cpd-color-border-interactive-secondary" => {
                (374, &mut self.border_interactive_secondary)
            }
            "--cpd-color-border-interactive-hovered" => (375, &mut self.border_interactive_hovered),
            "--cpd-color-border-interactive-pressed" => (376, &mut self.border_interactive_pressed),
            "--cpd-color-border-critical-primary" => (377, &mut self.border_critical_primary),
            "--cpd-color-border-critical-hovered" => (378, &mut self.border_critical_hovered),
            "--cpd-color-border-critical-subtle" => (379, &mut self.border_critical_subtle),
            "--cpd-color-border-success-subtle" => (380, &mut self.border_success_subtle),
            "--cpd-color-border-success-primary" => (381, &mut self.border_success_primary),
            "--cpd-color-border-info-subtle" => (382, &mut self.border_info_subtle),
            "--cpd-color-border-accent-subtle" => (383, &mut self.border_accent_subtle),
            "--cpd-color-border-accent-primary" => (384, &mut self.border_accent_primary),
            "--cpd-color-icon-primary" => (385, &mut self.icon_primary),
            "--cpd-color-icon-secondary" => (386, &mut self.icon_secondary),
            "--cpd-color-icon-tertiary" => (387, &mut self.icon_tertiary),
            "--cpd-color-icon-quaternary" => (388, &mut self.icon_quaternary),
            "--cpd-color-icon-disabled" => (389, &mut self.icon_disabled),
            "--cpd-color-icon-primary-alpha" => (390, &mut self.icon_primary_alpha),
            "--cpd-color-icon-secondary-alpha" => (391, &mut self.icon_secondary_alpha),
            "--cpd-color-icon-tertiary-alpha" => (392, &mut self.icon_tertiary_alpha),
            "--cpd-color-icon-quaternary-alpha" => (393, &mut self.icon_quaternary_alpha),
            "--cpd-color-icon-accent-tertiary" => (394, &mut self.icon_accent_tertiary),
            "--cpd-color-icon-accent-primary" => (395, &mut self.icon_accent_primary),
            "--cpd-color-icon-critical-primary" => (396, &mut self.icon_critical_primary),
            "--cpd-color-icon-success-primary" => (397, &mut self.icon_success_primary),
            "--cpd-color-icon-info-primary" => (398, &mut self.icon_info_primary),
            "--cpd-color-icon-on-solid-primary" => (399, &mut self.icon_on_solid_primary),
            "--cpd-color-icon-warning-primary" => (400, &mut self.icon_warning_primary),
            "--cpd-color-gradient-subtle-stop1" => (401, &mut self.gradient_subtle_stop1),
            "--cpd-color-gradient-subtle-stop2" => (402, &mut self.gradient_subtle_stop2),
            "--cpd-color-gradient-subtle-stop3" => (403, &mut self.gradient_subtle_stop3),
            "--cpd-color-gradient-subtle-stop4" => (404, &mut self.gradient_subtle_stop4),
            "--cpd-color-gradient-subtle-stop5" => (405, &mut self.gradient_subtle_stop5),
            "--cpd-color-gradient-subtle-stop6" => (406, &mut self.gradient_subtle_stop6),
            "--cpd-color-gradient-info-stop1" => (407, &mut self.gradient_info_stop1),
            "--cpd-color-gradient-info-stop2" => (408, &mut self.gradient_info_stop2),
            "--cpd-color-gradient-critical-stop1" => (409, &mut self.gradient_critical_stop1),
            "--cpd-color-gradient-critical-stop2" => (410, &mut self.gradient_critical_stop2),
            "--cpd-color-separator-primary" => (411, &mut self.separator_primary),
            "--cpd-color-separator-secondary" => (412, &mut self.separator_secondary),
            "--cpd-color-bg-canvas-default-level-1" => (413, &mut self.bg_canvas_default_level_1),
            "--cpd-color-bg-subtle-secondary-level-0" => {
                (414, &mut self.bg_subtle_secondary_level_0)
            }
            "--cpd-color-gradient-action-stop1" => (415, &mut self.gradient_action_stop1),
            "--cpd-color-gradient-action-stop2" => (416, &mut self.gradient_action_stop2),
            "--cpd-color-gradient-action-stop3" => (417, &mut self.gradient_action_stop3),
            "--cpd-color-gradient-action-stop4" => (418, &mut self.gradient_action_stop4),
            _ => return None,
        })
    }

    /// Overrides a token by its full CSS name. Returns `false` and changes nothing for an
    /// unknown name.
    ///
    /// Cascade, as CSS `var()` does: setting a primitive also sets every semantic alias
    /// that resolves to it in this theme, except the aliases already set by name. Setting
    /// a semantic name sets that token only, and it is left alone by later primitive
    /// overrides.
    pub fn set(&mut self, css_name: &str, color: Color) -> bool {
        let Some((index, slot)) = self.slot(css_name) else {
            return false;
        };
        *slot = color;
        if index >= PRIMITIVES {
            self.explicit[index / 64] |= 1u64 << (index % 64);
            return true;
        }
        let aliases = self.aliases;
        let explicit = self.explicit;
        for &(semantic, primitive) in aliases {
            if primitive != css_name {
                continue;
            }
            if let Some((index, slot)) = self.slot(semantic)
                && explicit[index / 64] & (1u64 << (index % 64)) == 0
            {
                *slot = color;
            }
        }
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

/// Shadows of the surfaces that float above the content (Element's `0 4px 24px` shadows).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadows {
    /// Menus and dialogs: `0 4px 24px rgb(0 0 0 / 10%)`, from `gray_1400`.
    pub raised: Shadow,
    /// Toasts and the auth card: the same shadow, twice as dark.
    pub floating: Shadow,
}

impl Shadows {
    /// The shadows of the palette `colors`, drawn in its darkest grey.
    pub const fn from_colors(colors: &Colors) -> Self {
        Self {
            raised: Shadow {
                color: Color {
                    a: 0.1,
                    ..colors.gray_1400
                },
                offset: Vector { x: 0.0, y: 4.0 },
                blur_radius: 24.0,
            },
            floating: Shadow {
                color: Color {
                    a: 0.2,
                    ..colors.gray_1400
                },
                offset: Vector { x: 0.0, y: 4.0 },
                blur_radius: 24.0,
            },
        }
    }
}

/// The active theme: colours, spacing, type scale, radii and shadows. Widgets read the active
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
    /// Shadows.
    pub shadow: Shadows,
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
        let shadow = Shadows::from_colors(&colors);
        Self {
            colors,
            space: Space::COMPOUND,
            font: Font::COMPOUND,
            radius: Radius::DEFAULT,
            shadow,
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

    /// Every `--cpd-color-*` name, in field order (generated).
    const NAMES: &[&str] = &[
        "--cpd-color-theme-bg",
        "--cpd-color-gray-100",
        "--cpd-color-gray-200",
        "--cpd-color-gray-300",
        "--cpd-color-gray-400",
        "--cpd-color-gray-500",
        "--cpd-color-gray-600",
        "--cpd-color-gray-700",
        "--cpd-color-gray-800",
        "--cpd-color-gray-900",
        "--cpd-color-gray-1000",
        "--cpd-color-gray-1100",
        "--cpd-color-gray-1200",
        "--cpd-color-gray-1300",
        "--cpd-color-gray-1400",
        "--cpd-color-red-100",
        "--cpd-color-red-200",
        "--cpd-color-red-300",
        "--cpd-color-red-400",
        "--cpd-color-red-500",
        "--cpd-color-red-600",
        "--cpd-color-red-700",
        "--cpd-color-red-800",
        "--cpd-color-red-900",
        "--cpd-color-red-1000",
        "--cpd-color-red-1100",
        "--cpd-color-red-1200",
        "--cpd-color-red-1300",
        "--cpd-color-red-1400",
        "--cpd-color-orange-100",
        "--cpd-color-orange-200",
        "--cpd-color-orange-300",
        "--cpd-color-orange-400",
        "--cpd-color-orange-500",
        "--cpd-color-orange-600",
        "--cpd-color-orange-700",
        "--cpd-color-orange-800",
        "--cpd-color-orange-900",
        "--cpd-color-orange-1000",
        "--cpd-color-orange-1100",
        "--cpd-color-orange-1200",
        "--cpd-color-orange-1300",
        "--cpd-color-orange-1400",
        "--cpd-color-yellow-100",
        "--cpd-color-yellow-200",
        "--cpd-color-yellow-300",
        "--cpd-color-yellow-400",
        "--cpd-color-yellow-500",
        "--cpd-color-yellow-600",
        "--cpd-color-yellow-700",
        "--cpd-color-yellow-800",
        "--cpd-color-yellow-900",
        "--cpd-color-yellow-1000",
        "--cpd-color-yellow-1100",
        "--cpd-color-yellow-1200",
        "--cpd-color-yellow-1300",
        "--cpd-color-yellow-1400",
        "--cpd-color-lime-100",
        "--cpd-color-lime-200",
        "--cpd-color-lime-300",
        "--cpd-color-lime-400",
        "--cpd-color-lime-500",
        "--cpd-color-lime-600",
        "--cpd-color-lime-700",
        "--cpd-color-lime-800",
        "--cpd-color-lime-900",
        "--cpd-color-lime-1000",
        "--cpd-color-lime-1100",
        "--cpd-color-lime-1200",
        "--cpd-color-lime-1300",
        "--cpd-color-lime-1400",
        "--cpd-color-green-100",
        "--cpd-color-green-200",
        "--cpd-color-green-300",
        "--cpd-color-green-400",
        "--cpd-color-green-500",
        "--cpd-color-green-600",
        "--cpd-color-green-700",
        "--cpd-color-green-800",
        "--cpd-color-green-900",
        "--cpd-color-green-1000",
        "--cpd-color-green-1100",
        "--cpd-color-green-1200",
        "--cpd-color-green-1300",
        "--cpd-color-green-1400",
        "--cpd-color-cyan-100",
        "--cpd-color-cyan-200",
        "--cpd-color-cyan-300",
        "--cpd-color-cyan-400",
        "--cpd-color-cyan-500",
        "--cpd-color-cyan-600",
        "--cpd-color-cyan-700",
        "--cpd-color-cyan-800",
        "--cpd-color-cyan-900",
        "--cpd-color-cyan-1000",
        "--cpd-color-cyan-1100",
        "--cpd-color-cyan-1200",
        "--cpd-color-cyan-1300",
        "--cpd-color-cyan-1400",
        "--cpd-color-blue-100",
        "--cpd-color-blue-200",
        "--cpd-color-blue-300",
        "--cpd-color-blue-400",
        "--cpd-color-blue-500",
        "--cpd-color-blue-600",
        "--cpd-color-blue-700",
        "--cpd-color-blue-800",
        "--cpd-color-blue-900",
        "--cpd-color-blue-1000",
        "--cpd-color-blue-1100",
        "--cpd-color-blue-1200",
        "--cpd-color-blue-1300",
        "--cpd-color-blue-1400",
        "--cpd-color-purple-100",
        "--cpd-color-purple-200",
        "--cpd-color-purple-300",
        "--cpd-color-purple-400",
        "--cpd-color-purple-500",
        "--cpd-color-purple-600",
        "--cpd-color-purple-700",
        "--cpd-color-purple-800",
        "--cpd-color-purple-900",
        "--cpd-color-purple-1000",
        "--cpd-color-purple-1100",
        "--cpd-color-purple-1200",
        "--cpd-color-purple-1300",
        "--cpd-color-purple-1400",
        "--cpd-color-fuchsia-100",
        "--cpd-color-fuchsia-200",
        "--cpd-color-fuchsia-300",
        "--cpd-color-fuchsia-400",
        "--cpd-color-fuchsia-500",
        "--cpd-color-fuchsia-600",
        "--cpd-color-fuchsia-700",
        "--cpd-color-fuchsia-800",
        "--cpd-color-fuchsia-900",
        "--cpd-color-fuchsia-1000",
        "--cpd-color-fuchsia-1100",
        "--cpd-color-fuchsia-1200",
        "--cpd-color-fuchsia-1300",
        "--cpd-color-fuchsia-1400",
        "--cpd-color-pink-100",
        "--cpd-color-pink-200",
        "--cpd-color-pink-300",
        "--cpd-color-pink-400",
        "--cpd-color-pink-500",
        "--cpd-color-pink-600",
        "--cpd-color-pink-700",
        "--cpd-color-pink-800",
        "--cpd-color-pink-900",
        "--cpd-color-pink-1000",
        "--cpd-color-pink-1100",
        "--cpd-color-pink-1200",
        "--cpd-color-pink-1300",
        "--cpd-color-pink-1400",
        "--cpd-color-alpha-gray-100",
        "--cpd-color-alpha-gray-200",
        "--cpd-color-alpha-gray-300",
        "--cpd-color-alpha-gray-400",
        "--cpd-color-alpha-gray-500",
        "--cpd-color-alpha-gray-600",
        "--cpd-color-alpha-gray-700",
        "--cpd-color-alpha-gray-800",
        "--cpd-color-alpha-gray-900",
        "--cpd-color-alpha-gray-1000",
        "--cpd-color-alpha-gray-1100",
        "--cpd-color-alpha-gray-1200",
        "--cpd-color-alpha-gray-1300",
        "--cpd-color-alpha-gray-1400",
        "--cpd-color-alpha-red-100",
        "--cpd-color-alpha-red-200",
        "--cpd-color-alpha-red-300",
        "--cpd-color-alpha-red-400",
        "--cpd-color-alpha-red-500",
        "--cpd-color-alpha-red-600",
        "--cpd-color-alpha-red-700",
        "--cpd-color-alpha-red-800",
        "--cpd-color-alpha-red-900",
        "--cpd-color-alpha-red-1000",
        "--cpd-color-alpha-red-1100",
        "--cpd-color-alpha-red-1200",
        "--cpd-color-alpha-red-1300",
        "--cpd-color-alpha-red-1400",
        "--cpd-color-alpha-orange-100",
        "--cpd-color-alpha-orange-200",
        "--cpd-color-alpha-orange-300",
        "--cpd-color-alpha-orange-400",
        "--cpd-color-alpha-orange-500",
        "--cpd-color-alpha-orange-600",
        "--cpd-color-alpha-orange-700",
        "--cpd-color-alpha-orange-800",
        "--cpd-color-alpha-orange-900",
        "--cpd-color-alpha-orange-1000",
        "--cpd-color-alpha-orange-1100",
        "--cpd-color-alpha-orange-1200",
        "--cpd-color-alpha-orange-1300",
        "--cpd-color-alpha-orange-1400",
        "--cpd-color-alpha-yellow-100",
        "--cpd-color-alpha-yellow-200",
        "--cpd-color-alpha-yellow-300",
        "--cpd-color-alpha-yellow-400",
        "--cpd-color-alpha-yellow-500",
        "--cpd-color-alpha-yellow-600",
        "--cpd-color-alpha-yellow-700",
        "--cpd-color-alpha-yellow-800",
        "--cpd-color-alpha-yellow-900",
        "--cpd-color-alpha-yellow-1000",
        "--cpd-color-alpha-yellow-1100",
        "--cpd-color-alpha-yellow-1200",
        "--cpd-color-alpha-yellow-1300",
        "--cpd-color-alpha-yellow-1400",
        "--cpd-color-alpha-lime-100",
        "--cpd-color-alpha-lime-200",
        "--cpd-color-alpha-lime-300",
        "--cpd-color-alpha-lime-400",
        "--cpd-color-alpha-lime-500",
        "--cpd-color-alpha-lime-600",
        "--cpd-color-alpha-lime-700",
        "--cpd-color-alpha-lime-800",
        "--cpd-color-alpha-lime-900",
        "--cpd-color-alpha-lime-1000",
        "--cpd-color-alpha-lime-1100",
        "--cpd-color-alpha-lime-1200",
        "--cpd-color-alpha-lime-1300",
        "--cpd-color-alpha-lime-1400",
        "--cpd-color-alpha-green-100",
        "--cpd-color-alpha-green-200",
        "--cpd-color-alpha-green-300",
        "--cpd-color-alpha-green-400",
        "--cpd-color-alpha-green-500",
        "--cpd-color-alpha-green-600",
        "--cpd-color-alpha-green-700",
        "--cpd-color-alpha-green-800",
        "--cpd-color-alpha-green-900",
        "--cpd-color-alpha-green-1000",
        "--cpd-color-alpha-green-1100",
        "--cpd-color-alpha-green-1200",
        "--cpd-color-alpha-green-1300",
        "--cpd-color-alpha-green-1400",
        "--cpd-color-alpha-cyan-100",
        "--cpd-color-alpha-cyan-200",
        "--cpd-color-alpha-cyan-300",
        "--cpd-color-alpha-cyan-400",
        "--cpd-color-alpha-cyan-500",
        "--cpd-color-alpha-cyan-600",
        "--cpd-color-alpha-cyan-700",
        "--cpd-color-alpha-cyan-800",
        "--cpd-color-alpha-cyan-900",
        "--cpd-color-alpha-cyan-1000",
        "--cpd-color-alpha-cyan-1100",
        "--cpd-color-alpha-cyan-1200",
        "--cpd-color-alpha-cyan-1300",
        "--cpd-color-alpha-cyan-1400",
        "--cpd-color-alpha-blue-100",
        "--cpd-color-alpha-blue-200",
        "--cpd-color-alpha-blue-300",
        "--cpd-color-alpha-blue-400",
        "--cpd-color-alpha-blue-500",
        "--cpd-color-alpha-blue-600",
        "--cpd-color-alpha-blue-700",
        "--cpd-color-alpha-blue-800",
        "--cpd-color-alpha-blue-900",
        "--cpd-color-alpha-blue-1000",
        "--cpd-color-alpha-blue-1100",
        "--cpd-color-alpha-blue-1200",
        "--cpd-color-alpha-blue-1300",
        "--cpd-color-alpha-blue-1400",
        "--cpd-color-alpha-purple-100",
        "--cpd-color-alpha-purple-200",
        "--cpd-color-alpha-purple-300",
        "--cpd-color-alpha-purple-400",
        "--cpd-color-alpha-purple-500",
        "--cpd-color-alpha-purple-600",
        "--cpd-color-alpha-purple-700",
        "--cpd-color-alpha-purple-800",
        "--cpd-color-alpha-purple-900",
        "--cpd-color-alpha-purple-1000",
        "--cpd-color-alpha-purple-1100",
        "--cpd-color-alpha-purple-1200",
        "--cpd-color-alpha-purple-1300",
        "--cpd-color-alpha-purple-1400",
        "--cpd-color-alpha-fuchsia-100",
        "--cpd-color-alpha-fuchsia-200",
        "--cpd-color-alpha-fuchsia-300",
        "--cpd-color-alpha-fuchsia-400",
        "--cpd-color-alpha-fuchsia-500",
        "--cpd-color-alpha-fuchsia-600",
        "--cpd-color-alpha-fuchsia-700",
        "--cpd-color-alpha-fuchsia-800",
        "--cpd-color-alpha-fuchsia-900",
        "--cpd-color-alpha-fuchsia-1000",
        "--cpd-color-alpha-fuchsia-1100",
        "--cpd-color-alpha-fuchsia-1200",
        "--cpd-color-alpha-fuchsia-1300",
        "--cpd-color-alpha-fuchsia-1400",
        "--cpd-color-alpha-pink-100",
        "--cpd-color-alpha-pink-200",
        "--cpd-color-alpha-pink-300",
        "--cpd-color-alpha-pink-400",
        "--cpd-color-alpha-pink-500",
        "--cpd-color-alpha-pink-600",
        "--cpd-color-alpha-pink-700",
        "--cpd-color-alpha-pink-800",
        "--cpd-color-alpha-pink-900",
        "--cpd-color-alpha-pink-1000",
        "--cpd-color-alpha-pink-1100",
        "--cpd-color-alpha-pink-1200",
        "--cpd-color-alpha-pink-1300",
        "--cpd-color-alpha-pink-1400",
        "--cpd-color-transparent",
        "--cpd-color-text-primary",
        "--cpd-color-text-secondary",
        "--cpd-color-text-disabled",
        "--cpd-color-text-action-primary",
        "--cpd-color-text-action-accent",
        "--cpd-color-text-action-success",
        "--cpd-color-text-link-external",
        "--cpd-color-text-critical-primary",
        "--cpd-color-text-success-primary",
        "--cpd-color-text-info-primary",
        "--cpd-color-text-on-solid-primary",
        "--cpd-color-text-decorative-1",
        "--cpd-color-text-decorative-2",
        "--cpd-color-text-decorative-3",
        "--cpd-color-text-decorative-4",
        "--cpd-color-text-decorative-5",
        "--cpd-color-text-decorative-6",
        "--cpd-color-text-badge-accent",
        "--cpd-color-text-badge-info",
        "--cpd-color-text-warning-primary",
        "--cpd-color-bg-subtle-primary",
        "--cpd-color-bg-subtle-secondary",
        "--cpd-color-bg-subtle-tertiary",
        "--cpd-color-bg-canvas-default",
        "--cpd-color-bg-canvas-disabled",
        "--cpd-color-bg-action-primary-rest",
        "--cpd-color-bg-action-primary-hovered",
        "--cpd-color-bg-action-primary-pressed",
        "--cpd-color-bg-action-primary-disabled",
        "--cpd-color-bg-action-secondary-rest",
        "--cpd-color-bg-action-secondary-hovered",
        "--cpd-color-bg-action-secondary-pressed",
        "--cpd-color-bg-action-tertiary-rest",
        "--cpd-color-bg-action-tertiary-hovered",
        "--cpd-color-bg-action-tertiary-selected",
        "--cpd-color-bg-critical-primary",
        "--cpd-color-bg-critical-hovered",
        "--cpd-color-bg-critical-subtle",
        "--cpd-color-bg-critical-subtle-hovered",
        "--cpd-color-bg-success-subtle",
        "--cpd-color-bg-success-rest",
        "--cpd-color-bg-success-hovered",
        "--cpd-color-bg-success-pressed",
        "--cpd-color-bg-info-subtle",
        "--cpd-color-bg-decorative-1",
        "--cpd-color-bg-decorative-2",
        "--cpd-color-bg-decorative-3",
        "--cpd-color-bg-decorative-4",
        "--cpd-color-bg-decorative-5",
        "--cpd-color-bg-decorative-6",
        "--cpd-color-bg-accent-rest",
        "--cpd-color-bg-accent-hovered",
        "--cpd-color-bg-accent-pressed",
        "--cpd-color-bg-accent-selected",
        "--cpd-color-bg-accent-subtle",
        "--cpd-color-bg-badge-accent",
        "--cpd-color-bg-badge-info",
        "--cpd-color-bg-badge-default",
        "--cpd-color-bg-badge-primary",
        "--cpd-color-bg-badge-secondary",
        "--cpd-color-bg-badge-critical",
        "--cpd-color-border-disabled",
        "--cpd-color-border-focused",
        "--cpd-color-border-interactive-primary",
        "--cpd-color-border-interactive-secondary",
        "--cpd-color-border-interactive-hovered",
        "--cpd-color-border-interactive-pressed",
        "--cpd-color-border-critical-primary",
        "--cpd-color-border-critical-hovered",
        "--cpd-color-border-critical-subtle",
        "--cpd-color-border-success-subtle",
        "--cpd-color-border-success-primary",
        "--cpd-color-border-info-subtle",
        "--cpd-color-border-accent-subtle",
        "--cpd-color-border-accent-primary",
        "--cpd-color-icon-primary",
        "--cpd-color-icon-secondary",
        "--cpd-color-icon-tertiary",
        "--cpd-color-icon-quaternary",
        "--cpd-color-icon-disabled",
        "--cpd-color-icon-primary-alpha",
        "--cpd-color-icon-secondary-alpha",
        "--cpd-color-icon-tertiary-alpha",
        "--cpd-color-icon-quaternary-alpha",
        "--cpd-color-icon-accent-tertiary",
        "--cpd-color-icon-accent-primary",
        "--cpd-color-icon-critical-primary",
        "--cpd-color-icon-success-primary",
        "--cpd-color-icon-info-primary",
        "--cpd-color-icon-on-solid-primary",
        "--cpd-color-icon-warning-primary",
        "--cpd-color-gradient-subtle-stop1",
        "--cpd-color-gradient-subtle-stop2",
        "--cpd-color-gradient-subtle-stop3",
        "--cpd-color-gradient-subtle-stop4",
        "--cpd-color-gradient-subtle-stop5",
        "--cpd-color-gradient-subtle-stop6",
        "--cpd-color-gradient-info-stop1",
        "--cpd-color-gradient-info-stop2",
        "--cpd-color-gradient-critical-stop1",
        "--cpd-color-gradient-critical-stop2",
        "--cpd-color-separator-primary",
        "--cpd-color-separator-secondary",
        "--cpd-color-bg-canvas-default-level-1",
        "--cpd-color-bg-subtle-secondary-level-0",
        "--cpd-color-gradient-action-stop1",
        "--cpd-color-gradient-action-stop2",
        "--cpd-color-gradient-action-stop3",
        "--cpd-color-gradient-action-stop4",
    ];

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
    fn every_colour_name_roundtrips_through_get_and_set() {
        let probe = rgb(1, 2, 3);
        assert_eq!(NAMES.len(), 419);
        for name in NAMES {
            // A fresh theme per name: a primitive override cascades into its aliases.
            let mut colors = Tokens::light().colors;
            assert!(colors.set(name, probe), "{name}");
            assert_eq!(colors.get(name), Some(probe), "{name}");
        }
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
    fn set_to_same_colour_keeps_colors_equal() {
        // Setting a token to the value it already has changes the explicit flags and the
        // cascade bookkeeping, not the colours: the values still compare equal.
        let before = Tokens::light().colors;
        let mut colors = before.clone();
        assert!(colors.set("--cpd-color-text-primary", before.text_primary));
        assert!(colors.set("--cpd-color-gray-1400", before.gray_1400));
        assert_eq!(colors, before);
    }

    #[test]
    fn palettes_differ_between_light_and_dark() {
        assert_ne!(Tokens::light().colors, Tokens::dark().colors);
    }

    #[test]
    fn shadows_raised_is_lighter_than_floating() {
        for tokens in [Tokens::light(), Tokens::dark()] {
            let shadow = tokens.shadow;
            assert!(shadow.raised.color.a < shadow.floating.color.a);
            assert_eq!(shadow.raised.color.a, 0.1);
            assert_eq!(shadow.floating.color.a, 0.2);
            assert_eq!(shadow.raised.offset, Vector { x: 0.0, y: 4.0 });
            assert_eq!(shadow.floating.blur_radius, 24.0);
        }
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

    #[test]
    fn overriding_primitive_cascades_to_semantic() {
        // text-primary, icon-primary and bg-action-primary-rest all resolve to gray-1400.
        let mut colors = Tokens::light().colors;
        let probe = rgb(1, 2, 3);
        assert!(colors.set("--cpd-color-gray-1400", probe));
        assert_eq!(colors.text_primary, probe);
        assert_eq!(colors.icon_primary, probe);
        assert_eq!(colors.bg_action_primary_rest, probe);
    }

    #[test]
    fn explicit_semantic_override_survives_primitive_override() {
        let mut colors = Tokens::light().colors;
        let explicit = rgb(1, 2, 3);
        let primitive = rgb(4, 5, 6);
        assert!(colors.set("--cpd-color-text-primary", explicit));
        assert!(colors.set("--cpd-color-gray-1400", primitive));
        assert_eq!(colors.text_primary, explicit);
        assert_eq!(colors.icon_primary, primitive);
    }

    #[test]
    fn override_does_not_touch_unrelated_semantics() {
        // text-secondary is gray-900, border-focused is blue-900: neither follows gray-1400.
        let before = Tokens::light().colors;
        let mut colors = before.clone();
        assert!(colors.set("--cpd-color-gray-1400", rgb(1, 2, 3)));
        assert_eq!(colors.text_secondary, before.text_secondary);
        assert_eq!(colors.border_focused, before.border_focused);
        assert_eq!(colors.bg_canvas_default, before.bg_canvas_default);
    }

    #[test]
    fn cascade_follows_theme_specific_alias() {
        // bg-canvas-default-level-1 is gray-300 in dark, theme-bg in light.
        let probe = rgb(1, 2, 3);
        let mut dark = Tokens::dark().colors;
        assert!(dark.set("--cpd-color-gray-300", probe));
        assert_eq!(dark.bg_canvas_default_level_1, probe);

        let mut light = Tokens::light().colors;
        assert!(light.set("--cpd-color-gray-300", probe));
        assert_ne!(light.bg_canvas_default_level_1, probe);
        assert!(light.set("--cpd-color-theme-bg", probe));
        assert_eq!(light.bg_canvas_default_level_1, probe);
    }
}
