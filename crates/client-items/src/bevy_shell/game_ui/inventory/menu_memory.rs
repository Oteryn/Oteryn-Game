//! The choices of the container menu (`containerSettings` of `containers.lua`): one set for all
//! containers, and it comes back at the character's next login.
use super::*;
use crate::bevy_shell::owner::ActivePlay;
use oteryn_client_runtime::container_sort::SortKey;

const NAME: &str = "container_menu";

/// What the containers were sorted by last, and whether from the last to the first.
pub type Order = (SortKey, bool);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Choices {
    pub containers_first: bool,
    pub move_nested: bool,
    pub manual: bool,
    /// The saved option this was chosen under, and the choice; a changed option starts anew.
    pub nested: Option<(bool, bool)>,
    pub order: Option<Order>,
}
type Stored = (bool, bool, bool, Option<(bool, bool)>, Option<(u8, bool)>);

impl Choices {
    fn stored(self) -> Stored {
        let order = self.order.map(|(key, descending)| (key as u8, descending));
        let nested = self.nested;
        (
            self.containers_first,
            self.move_nested,
            self.manual,
            nested,
            order,
        )
    }
    fn read((containers_first, move_nested, manual, nested, order): Stored) -> Self {
        let order = order.and_then(|(key, descending)| {
            [
                SortKey::Name,
                SortKey::Weight,
                SortKey::Expiry,
                SortKey::StackSize,
                SortKey::Charges,
            ]
            .into_iter()
            .find(|sort| *sort as u8 == key)
            .map(|sort| (sort, descending))
        });
        Self {
            containers_first,
            move_nested,
            manual,
            nested,
            order,
        }
    }
}

/// The choices of a play session.
#[derive(Clone, Copy, Debug)]
pub struct Session {
    generation: u64,
    choices: Choices,
    /// The saved manual mode was given to the session.
    manual_given: bool,
}

impl InventoryUi {
    pub fn choices(&self) -> Choices {
        self.choices
            .map(|session| session.choices)
            .unwrap_or_default()
    }
    /// Whether a sort reaches nested containers: what the player chose under this saved option,
    /// or else the option itself.
    pub fn sorts_nested(&self, option: bool) -> bool {
        self.choices()
            .nested
            .filter(|(under, _)| *under == option)
            .map_or(option, |(_, nested)| nested)
    }
    pub fn choose(&mut self, owner: &HostOwner, change: impl FnOnce(&mut Choices)) {
        if let Some(session) = &mut self.choices {
            change(&mut session.choices);
            owner.remember(NAME, &session.choices.stored());
        }
    }
}

/// Reads the choices at the start of a session and follows the manual mode, which a key turns
/// on and off too.
pub(super) fn follow(ui: &mut InventoryUi, owner: &HostOwner, play: &ActivePlay) {
    let generation = owner.generation();
    let mut session = ui
        .choices
        .filter(|session| session.generation == generation)
        .unwrap_or_else(|| Session {
            generation,
            choices: owner.recall(NAME).map(Choices::read).unwrap_or_default(),
            manual_given: false,
        });
    let mode = play.link.container_manual_sort_mode();
    let given = session.manual_given;
    if mode.selected && !given {
        if session.choices.manual && !mode.active() {
            play.link.toggle_container_manual_sort();
        }
        session.manual_given = true;
    }
    ui.choices = Some(session);
    if given && session.choices.manual != mode.active() {
        let option = owner.settings.preferences.gameplay.sort_recursive;
        ui.choose(owner, |choices| {
            choices.manual = mode.active();
            if choices.manual {
                choices.containers_first = false;
                choices.nested = Some((option, false));
                choices.order = None;
            }
        });
    }
}
