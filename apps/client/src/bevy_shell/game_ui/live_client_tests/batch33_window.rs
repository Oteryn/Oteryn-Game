//! Controls and texts of one named window, and a session of a known character.
use super::{Live, Server, texts};
use crate::bevy_shell::{
    click_harness::{Client, TestResult, options_page::named},
    owner::HostOwner,
};
use bevy::prelude::*;
use oteryn_session::test_support::wire::DomainSnapshot;

/// The button below the named node that reads exactly this.
pub(in crate::bevy_shell) fn button_in(app: &mut App, root: &str, caption: &str) -> Option<Entity> {
    let mut open = vec![named(app, root)?];
    let world = app.world();
    while let Some(entity) = open.pop() {
        if world.get::<bevy::ui_widgets::Button>(entity).is_some()
            && texts(world, entity) == caption
        {
            return Some(entity);
        }
        if let Some(children) = world.get::<Children>(entity) {
            open.extend(children.iter());
        }
    }
    None
}

/// Every text below the named node, one per line; empty without the node.
pub(in crate::bevy_shell) fn texts_in(app: &mut App, root: &str) -> String {
    named(app, root).map_or_else(String::new, |root| texts(app.world(), root))
}

impl Live {
    /// Joins as the character of this UUID, as the character selection does.
    pub fn as_character(
        size: [u32; 2],
        character: &str,
        capabilities: &[u32],
        domains: &[DomainSnapshot<'_>],
    ) -> TestResult<Self> {
        let (play, server) = Server::admit_as(character, capabilities, domains)?;
        let client = Client::new(size, |owner: &mut HostOwner, _| {
            owner.play = Some(play);
            Ok(())
        })?;
        Ok(Self { client, server })
    }
}
