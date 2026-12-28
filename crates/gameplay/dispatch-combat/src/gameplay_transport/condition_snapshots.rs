//! Read-only current condition projection on the same independently fenced source transaction.
//! It carries native coordinates and qualified generation pins, never invented VIS2 coordinates.
//! Numeric capability/domain admission and the client renderer remain separate registry owners.

use crate::content::QualifiedNativeEntryRoom;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::spell_item_transaction::{SpellItemAuthority, check_transaction};
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementPositionSnapshot};
use crate::spell::cast::PlayerSpellState;
use crate::spell::owned_cast_facts::{CastFactsBinding, OwnedCastFacts};
use crate::world_runtime::LocalObjectRuntime;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_foundation::foundation::condition::{
    ConditionStore, TemporaryDisplayedAppearance,
};
use oteryn_protocol_oteryn::actor_condition_snapshot_candidate as codec;
use oteryn_protocol_oteryn::actor_condition_snapshot_candidate::{Snapshot, TemporaryAppearance};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use sqlx::{Postgres, Transaction};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Unqualified,
    Stale,
    Codec,
}

#[derive(Debug, Clone)]
pub struct PreparedConditionSnapshot {
    pub snapshot: Snapshot,
    pub bytes: Vec<u8>,
    pub state: PlayerSpellState,
    pub position: MovementPositionSnapshot,
    pub facts: CastFactsBinding,
    pub equipment: crate::durability::character_equipment::EquipmentSnapshot,
}

impl PreparedConditionSnapshot {
    pub fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    /// The publisher supplies another independently read owner projection while
    /// retaining runtime -> player locks. Historical payload bytes grant no authority.
    pub fn validate_current(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        current: &OwnedCastFacts,
        now_us: u64,
    ) -> Result<(), Error> {
        let pin = runtime.content_pin();
        let b = current.binding();
        if b != &self.facts
            || current.equipment() != &self.equipment
            || states.get(runtime, b.actor, b.session) != Some(&self.state)
            || runtime
                .read_actor_position(b.actor)
                .map_err(|_| Error::Stale)?
                != self.position
            || pin.server_artifact_digest() != self.snapshot.content
            || pin.map_revision_digest() != self.snapshot.map
            || pin.frame_binding_digest() != self.snapshot.frame
        {
            return Err(Error::Stale);
        }
        let (invisible, light, appearance) = current_fields(self.state.owned_conditions(), now_us)?;
        if now_us < self.snapshot.owner_time_us
            || invisible != self.snapshot.invisible
            || light != self.snapshot.condition_light
            || appearance != self.snapshot.temporary_appearance
        {
            return Err(Error::Stale);
        }
        Ok(())
    }
}

pub fn current_fields<S: Clone>(
    store: &ConditionStore<S>,
    now: u64,
) -> Result<(bool, Option<codec::Light>, Option<TemporaryAppearance>), Error> {
    if !store.accepts_time(now) {
        return Err(Error::Stale);
    }
    let light = store
        .light_at(now)
        .map(|(level, color)| {
            color
                .map(|color| codec::Light { level, color })
                .ok_or(Error::Unqualified)
        })
        .transpose()?;
    let appearance = store
        .displayed_temporary_appearance_at(now)
        .map(|shown| match shown {
            TemporaryDisplayedAppearance::Item(item) => TemporaryAppearance::Item {
                key: item.definition_key().to_owned(),
                revision: item.revision_ref().to_owned(),
                artifact: item.artifact_digest(),
            },
            TemporaryDisplayedAppearance::Outfit(outfit) => TemporaryAppearance::Outfit {
                key: outfit.outfit_key.clone(),
                colours: outfit.colours,
                addons: outfit.addons,
                mount: outfit.mount_key.clone(),
            },
        });
    Ok((store.invisible_at(now), light, appearance))
}

#[allow(clippy::too_many_arguments)]
pub async fn prepare_current_player_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    objects: &LocalObjectRuntime,
    content: &NativeGameplayState,
    owned: &OwnedCastFacts,
    actor: ExactActorRef,
    session: GameSessionId,
    now_us: u64,
) -> Result<PreparedConditionSnapshot, Error> {
    check_transaction(tx, authority)
        .await
        .map_err(|_| Error::Unqualified)?;
    let b = owned.binding();
    let scope = runtime.binding();
    let pin = runtime.content_pin();
    let state = states.get(runtime, actor, session).ok_or(Error::Stale)?;
    if b.actor != actor
        || b.session != session
        || b.player_revision != state.revision()
        || authority.command().game_session_id() != session
        || authority.character_id_bytes() != b.character
        || authority.runtime_scope() != scope.runtime_scope()
        || authority.scope_generation() != scope.scope_generation().get()
        || content.source_digest() != b.content_digest
        || authority.compatible_content_digest() != b.content_digest
        || pin.server_artifact_digest() != b.content_digest
    {
        return Err(Error::Unqualified);
    }
    let position = runtime
        .read_actor_position(actor)
        .map_err(|_| Error::Stale)?;
    // This is the actual signed source cell/frame qualification used by combat,
    // including mutable Item placements read in this same physical SQL transaction.
    let tile = crate::spell::world_execution::qualified_combat_tile_in_transaction(
        tx,
        authority,
        room,
        runtime,
        objects,
        position.position(),
    )
    .await
    .map_err(|_| Error::Unqualified)?;
    if !tile.ground_present() {
        return Err(Error::Unqualified);
    }
    let (invisible, condition_light, temporary_appearance) =
        current_fields(state.owned_conditions(), now_us)?;
    match &temporary_appearance {
        Some(TemporaryAppearance::Item {
            key,
            revision,
            artifact,
        }) => {
            let unqualified = *artifact != content.source_digest()
                || (content.item_policy(key, revision).is_none()
                    && content
                        .spell_appearances()
                        .and_then(|r| r.for_item(key, revision))
                        .is_none());
            if unqualified {
                return Err(Error::Unqualified);
            }
        }
        Some(TemporaryAppearance::Outfit {
            key,
            colours,
            addons,
            mount,
        }) => {
            let look = state
                .owned_conditions()
                .outfit_at(now_us)
                .ok_or(Error::Unqualified)?;
            let selection = crate::domain::appearance::AppearanceSelection {
                outfit_key: key.clone(),
                colours: *colours,
                addons: *addons,
                mount_key: mount.clone(),
            };
            if !content
                .spell_appearances()
                .and_then(|registry| registry.for_selection(look, &selection))
                .is_some_and(|member| member.source_digest() == content.source_digest())
                && !oteryn_gameplay_dispatch_core::gameplay_transport::quest_disguise::qualified_carried_disguise(content, look, &selection)
            {
                return Err(Error::Unqualified);
            }
        }
        None => {}
    }
    let p = position.position();
    let snapshot = Snapshot {
        entity: EntityRef {
            identity: actor.placement_identity(),
            generation: actor.actor_local_generation(),
        },
        content: pin.server_artifact_digest(),
        map: pin.map_revision_digest(),
        frame: pin.frame_binding_digest(),
        x: p.x,
        y: p.y,
        floor: crate::movement::interest::tibia_floor(p.floor).ok_or(Error::Unqualified)?,
        owner_time_us: now_us,
        player_revision: state.revision(),
        invisible,
        condition_light,
        temporary_appearance,
    };
    let bytes = codec::encode(&snapshot).map_err(|_| Error::Codec)?;
    Ok(PreparedConditionSnapshot {
        snapshot,
        bytes,
        state: state.clone(),
        position,
        facts: b.clone(),
        equipment: owned.equipment().clone(),
    })
}
