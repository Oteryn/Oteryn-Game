//! A rune answered from memory (channel memory save design 8.4).
//!
//! The rune comes from the copy of what the Character carries, the target from the live Channel,
//! and the cast is the one of a spell without items. The used charge is one entry of the list,
//! recorded after the last check of the cast and before its effect, under the same guards: the
//! player sees either both or nothing, and nothing is awaited but the copy.
//!
//! A worn rune, the Tibiadrome (where no charge is used up), a rune that changes the ground or a
//! creature's owner, a hit on a player and a hit that a quest counts stay with
//! [`ComposedFreshAdmission::use_legacy_rune`] and its transaction.
use super::super::container_view;
use super::*;
pub use oteryn_gameplay_dispatch_combat::gameplay_transport::rune_use_bridge::from_memory::CarriedRuneSource;

/// The rune use of `intent`, if it is one that memory may answer. `None` hands the USE on, and
/// nothing has happened.
pub(in crate::gameplay_transport) async fn dispatch<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    command: UseCommand,
    intent: &UseIntent,
    (view, containers, visibility): (
        Option<&SessionItemView>,
        Option<&container_view::ContainerViewState>,
        Option<&SessionVisibility>,
    ),
    selected: &SelectedCapabilities,
) -> Option<UseOutcome> {
    if !selected.contains(CAPABILITY_RUNE_USE_V1) || intent.use_with_map_item.is_some() {
        return None;
    }
    let plain = is_plain(intent);
    let (definition, source) = match intent.target {
        UseTarget::Item(handle) => {
            let view = view?;
            let key = view
                .resolve(handle)
                .filter(|key| !plain || view.is_backpack_entry(key))?;
            let ItemKey::Instance(instance) = key else {
                return None;
            };
            let definition = view
                .projected_definition(key)
                .or_else(|| containers?.projected_definition(key))?;
            (definition, CarriedRuneSource::Item(instance))
        }
        UseTarget::ItemByDefinition(definition) if !plain => {
            (definition, CarriedRuneSource::Definition(definition))
        }
        _ => return None,
    };
    if !authority.is_rune_use_source(definition).await {
        return None;
    }
    authority
        .use_rune_from_memory(
            actor,
            command,
            intent,
            source,
            shown(intent, visibility),
            selected.contains(oteryn_protocol_oteryn::world_object::CAPABILITY_FIELD_RUNES_V1),
        )
        .await
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn use_carried_rune(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: CarriedRuneSource,
        visible: bool,
        field_runes: bool,
    ) -> Option<UseOutcome> {
        self.combat()
            .use_carried_rune(actor, command, intent, source, visible, field_runes)
            .await
    }
}
