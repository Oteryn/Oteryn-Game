//! Controls that stay while the window around them is drawn again: a slider keeps its drag, a
//! field its cursor, a list its scroll position and a button its press.
use super::{tables::Table, *};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DraftRole {
    Search(u32),
    Class,
    Tier,
    Depot,
    Anonymous,
    /// The number tells lists of the same table apart that start at their top.
    Table(Table, u32),
    Quantity(usize, [u8; 16]),
    CreateAmount(u32),
    Price(u32),
    Button(&'static str),
    /// A button for one offer: with another offer in its place a press on the way is lost.
    Offer(&'static str, Option<[u8; 16]>),
}

#[derive(Component)]
pub(super) struct Draft {
    role: DraftRole,
    stamp: u64,
}

#[derive(Default)]
pub(super) struct Drafts<'a>(pub(super) Vec<(Entity, &'a Draft)>);

/// Whether content differs from what a kept list last drew.
pub(super) fn stamp(content: &impl std::fmt::Debug) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    format!("{content:?}").hash(&mut hasher);
    hasher.finish()
}

impl Drafts<'_> {
    /// The kept control of this role under `parent`, or a new one, which `spawn` puts there.
    pub(super) fn keep(
        &mut self,
        commands: &mut Commands,
        parent: Entity,
        role: DraftRole,
        spawn: impl FnOnce(&mut Commands) -> Entity,
    ) -> Entity {
        self.keep_stamped(commands, parent, role, 0, spawn).0
    }

    /// Also tells whether a kept control last drew other content.
    pub(super) fn keep_stamped(
        &mut self,
        commands: &mut Commands,
        parent: Entity,
        role: DraftRole,
        stamp: u64,
        spawn: impl FnOnce(&mut Commands) -> Entity,
    ) -> (Entity, bool) {
        if let Some(index) = self.0.iter().position(|(_, draft)| draft.role == role) {
            let (entity, draft) = self.0.swap_remove(index);
            let changed = draft.stamp != stamp;
            commands
                .entity(entity)
                .try_insert((ChildOf(parent), Draft { role, stamp }));
            return (entity, changed);
        }
        let entity = spawn(commands);
        commands.entity(entity).try_insert(Draft { role, stamp });
        (entity, false)
    }
}
