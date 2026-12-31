//! Shared look: the OTClient styles 10-comboboxes, 10-listboxes, 10-items, 10-progressbars and
//! 30-messageboxes, and the row colours of its cyclopedia. See OTCLIENT-LICENSE.txt in game_ui.
use super::*;

/// A list's ground and its dark and light edges.
pub(super) const GROUND: Color = Color::srgb_u8(64, 64, 64);
pub(super) const EDGE_DARK: Color = Color::srgb_u8(20, 20, 20);
pub(super) const EDGE_LIGHT: Color = Color::srgb_u8(117, 117, 117);
/// Even, odd, hovered and selected rows.
pub(super) const ROWS: [Color; 2] = [Color::srgb_u8(72, 72, 72), Color::srgb_u8(65, 65, 65)];
pub(super) const ROW_HOVER: Color = Color::srgb_u8(80, 80, 80);
pub(super) const ROW_SELECTED: Color = Color::srgb_u8(88, 88, 88);
/// The edge of the selected and of the hovered picture.
pub(super) const PICKED: Color = Color::WHITE;
pub(super) const TILE_HOVER: Color = Color::srgb_u8(145, 145, 145);
/// Lies over the picture of something the player cannot use.
pub(super) const DISABLED_SHADE: Color = Color::srgba(0., 0., 0., 0.55);
/// The entries of a combo box menu.
pub(super) const MENU: Color = Color::srgb_u8(54, 54, 54);
pub(super) const MENU_HOVER: Color = Color::srgba_u8(134, 134, 136, 80);
pub(super) const MENU_HOVER_TEXT: Color = Color::srgb_u8(244, 244, 244);
/// The hover text (corelib/ui/tooltip.lua).
pub(super) const HINT: [Color; 3] = [
    Color::srgb_u8(192, 192, 192),
    Color::srgb_u8(63, 63, 63),
    Color::srgb_u8(76, 76, 76),
];

/// Above every dialog of the game (at most 300), below the diagnostics (400 and up).
pub(super) const QUESTION_LAYER: GlobalZIndex = GlobalZIndex(320);
pub(super) const MENU_LAYER: GlobalZIndex = GlobalZIndex(330);
pub(super) const HINT_LAYER: GlobalZIndex = GlobalZIndex(340);

pub(super) fn sunken() -> BorderColor {
    BorderColor {
        top: EDGE_DARK,
        left: EDGE_DARK,
        bottom: EDGE_LIGHT,
        right: EDGE_LIGHT,
    }
}
