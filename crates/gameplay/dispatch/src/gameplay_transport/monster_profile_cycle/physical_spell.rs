//! The database half of `oteryn-gameplay-dispatch-monsters`' source attacks: the party levels of one
//! turn and the detached map read of the beam of Ghulosh.
mod ghulosh_beam;
use super::*;
use std::collections::BTreeMap;

pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::physical_spell::{ReferenceParties, record_native_player_hit};
pub(super) use oteryn_gameplay_dispatch_monsters::gameplay_transport::monster_profile_cycle::physical_spell::{execute_proposals, is_detached_ghulosh_beam, reaches_players, reference_parties_from_facts};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_monsters::gameplay_transport::monster_profile_cycle::physical_spell::{drain_due_through, next_source_due_time, prepare_mushroom_reader, prepare_rotten_massive_reader};
use oteryn_gameplay_dispatch_monsters::gameplay_transport::monster_profile_cycle::physical_spell::join_reference_parties;

pub(crate) async fn read_reference_parties(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    authority: &crate::durability::spell_item_transaction::SpellItemScopeAuthority,
    root: &crate::durability::DurabilityRoot,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    enabled: bool,
) -> ReferenceParties {
    if !enabled {
        return BTreeMap::new();
    }
    let Ok(census) = runtime.positioned_player_census() else {
        return BTreeMap::new();
    };
    // Resolve each actor's Character from the journal once. Membership never comes from a cache.
    let mut views = Vec::new();
    for (actor, _, session) in census {
        let Ok(view) =
            crate::durability::world_party::read_world_party_for_scope_actor_in_transaction(
                tx, root, authority, runtime, actor, session,
            )
            .await
        else {
            return BTreeMap::new();
        };
        views.push((actor, session, view));
    }
    join_reference_parties(runtime, states, &views)
}
