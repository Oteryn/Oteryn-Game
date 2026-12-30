//! The building parts of the large windows (Market, Store, Cyclopedia, Wheel, Forge,
//! Proficiency, Houses). README.md lists each part with its event and one example.
//! Sizes and colours come from the OTClient styles; see OTCLIENT-LICENSE.txt in game_ui.
use super::{
    super::{owner::HostOwner, ui::Skins},
    GameModal,
    modal::ModalGuard,
    prey::portraits,
};
use bevy::{prelude::*, ui_widgets::ValueChange};
use oteryn_client_ui_bevy as source;

mod amount;
mod bars;
mod combo;
mod fields;
mod hover;
mod list;
mod local;
mod question;
mod style;
mod symbol;
mod tabs;
#[cfg(test)]
mod tests;
mod tile;

pub(in crate::bevy_shell::game_ui) use amount::{Amount, AmountSpec, amount};
pub(in crate::bevy_shell::game_ui) use bars::{
    Progress, arrow, mark, progress, progress_art, scrollbar,
};
pub(in crate::bevy_shell::game_ui) use combo::{Combo, combo};
pub(in crate::bevy_shell::game_ui) use fields::{SearchSpec, check_box, search};
pub(in crate::bevy_shell::game_ui) use hover::HoverText;
pub(in crate::bevy_shell::game_ui) use list::{
    Cell, Cells, FillCell, List, ListSpec, Opened, list,
};
#[cfg(test)]
pub(in crate::bevy_shell::game_ui) use local::draw_pictures;
pub(in crate::bevy_shell::game_ui) use local::{
    LocalPicture, caption_icon, exact, icon, local_over, local_size, over,
};
pub(in crate::bevy_shell::game_ui) use question::{Answer, ask};
pub(in crate::bevy_shell::game_ui) use symbol::{Pictured, Symbol};
pub(in crate::bevy_shell::game_ui) use tabs::{TabsSpec, tabs};
pub(in crate::bevy_shell::game_ui) use tile::{Picture, Tile, picture, tile};

/// What a closed popup reports. It is sent in `Last`: until then the modal fence of the frame
/// still belongs to the popup, and a window's `ModalGuard` would refuse the event.
#[derive(Resource, Default)]
struct Outcomes {
    /// The combo box and the option picked in its menu, if any.
    choices: Vec<(Entity, Option<usize>)>,
    /// The asking entity and whether the player said Yes.
    answers: Vec<(Entity, bool)>,
}

/// The player's choice of a row, option or tab.
fn chosen(source: Entity, index: usize) -> ValueChange<usize> {
    ValueChange {
        source,
        value: index,
        is_final: true,
    }
}

pub(super) fn install(app: &mut App) {
    app.init_resource::<Outcomes>()
        .init_resource::<hover::HoverState>()
        .add_message::<bevy::input::keyboard::KeyboardInput>()
        .add_systems(
            Update,
            (
                amount::project,
                bars::project,
                (combo::keys, combo::paint, combo::project).chain(),
                fields::changes,
                fields::marks,
                (hover::resolve, hover::present).chain(),
                (list::project, list::paint).chain(),
                question::keys,
            ),
        )
        .add_systems(Last, (combo::deliver, question::deliver));
    pictures(app);
}

/// Draws the pictures of the player's own folder.
fn pictures(app: &mut App) {
    app.add_systems(
        PostUpdate,
        (
            local::resolve,
            symbol::resolve,
            symbol::tiles,
            symbol::states,
        )
            .chain()
            .before(bevy::ui::UiSystems::Layout),
    );
}
#[cfg(test)]
pub(in crate::bevy_shell::game_ui) use local::probe;
