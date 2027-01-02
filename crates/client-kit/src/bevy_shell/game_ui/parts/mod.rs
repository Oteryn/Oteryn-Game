//! The building parts of the large windows (Market, Store, Cyclopedia, Wheel, Forge,
//! Proficiency, Houses). README.md lists each part with its event and one example.
//! Sizes and colours come from the OTClient styles; see OTCLIENT-LICENSE.txt in game_ui.
use super::{
    super::{owner::HostOwner, ui::Skins},
    GameModal,
    modal::ModalGuard,
    portraits,
};
use bevy::{prelude::*, ui_widgets::ValueChange};
use oteryn_client_ui_bevy as source;

pub mod amount;
mod bars;
pub mod combo;
mod fields;
pub mod hover;
pub mod imbuements;
pub mod list;
pub mod local;
pub mod question;
mod sign;
mod style;
pub mod symbol;
pub mod tabs;
pub mod tile;

pub use amount::{Amount, AmountSpec, amount};
pub use bars::{
    POINTERS, Progress, arrow, drawing, mark, progress, progress_art, scrollbar,
    scrollbar_when_needed,
};
pub use combo::{Combo, combo};
pub use fields::{Hinted, SearchSpec, check_box, clear_button, search};
pub use hover::HoverText;
pub use list::{Cell, Cells, FillCell, List, ListSpec, Opened, grid, list};
#[cfg(any(test, feature = "test-support"))]
pub use local::draw_pictures;
pub use local::{LocalPicture, caption_icon, exact, icon, local_over, local_size, over};
pub use question::{Answer, ask};
pub use sign::help_sign;
pub use symbol::{Pictured, Symbol};
pub use tabs::{TabsSpec, tabs};
pub use tile::{Picture, Tile, picture, tile};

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

/// Tells the windows what was typed, for a window that reads the text in the same frame.
#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub struct FieldChanges;

pub fn install(app: &mut App) {
    app.init_resource::<Outcomes>()
        .init_resource::<hover::HoverState>()
        .add_message::<bevy::input::keyboard::KeyboardInput>()
        .add_systems(
            Update,
            (
                amount::project,
                (bars::project, bars::needed),
                (combo::keys, combo::paint, combo::project).chain(),
                fields::changes.in_set(FieldChanges),
                (fields::marks, fields::hints),
                (hover::resolve, hover::present).chain(),
                (list::project, list::paint).chain(),
                question::keys,
            ),
        )
        .add_systems(Last, (combo::deliver, question::deliver));
    pictures(app);
}

/// Draws the pictures of the player's own folder.
pub fn pictures(app: &mut App) {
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
