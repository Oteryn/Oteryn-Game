//! Current bounded native tile projection; immutable command receipt persistence owns bytes.

use crate::foundation::{ChannelRuntimeV1, GameSessionId, MovementLocalPosition};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::tibiadrome::modifiers::ModifierOwner;
use oteryn_gameplay_entities::runtime_actor_carrier::tibiadrome_modifiers::DromeModifier;
use oteryn_protocol_oteryn::arena as wire;

pub fn publish_hazard(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    runtime: &ChannelRuntimeV1,
    modifiers: &mut ModifierOwner,
    kind: DromeModifier,
    positions: &[MovementLocalPosition],
    deadline: u64,
) -> bool {
    let kind = match kind {
        DromeModifier::TheFloorIsLava => wire::DromeHazardKind::Lava,
        DromeModifier::BeamMeUp => wire::DromeHazardKind::Beam,
        DromeModifier::TankedUp => wire::DromeHazardKind::Tanked,
        DromeModifier::SownSorrow => wire::DromeHazardKind::Sorrow,
        DromeModifier::BadRoots => wire::DromeHazardKind::Roots,
        _ => return false,
    };
    let Some(positions) = positions
        .iter()
        .map(|at| {
            owner
                .host
                .wire_observation(runtime, *at)
                .map(|value| value.actor_position)
        })
        .collect::<Option<Vec<_>>>()
    else {
        return false;
    };
    modifiers.hazards.retain(|hazard| hazard.kind != kind);
    modifiers.hazards.push(wire::DromeHazard {
        kind,
        expires_at_micros: deadline,
        positions,
    });
    true
}

pub fn snapshot(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    session: GameSessionId,
) -> Option<wire::DromeHazards> {
    let live = owner.states.tibiadrome.live.lock().ok()?;
    let current = live.get(&session).filter(|current| !current.ended)?;
    let battle = current.battle.lock().ok()?;
    snapshot_battle(&battle, owner.owner_now().get())
}

pub(in crate::gameplay_transport::tibiadrome) fn snapshot_battle(
    battle: &oteryn_gameplay_dispatch_core::gameplay_transport::tibiadrome::Battle,
    now: u64,
) -> Option<wire::DromeHazards> {
    if battle.ended {
        return None;
    }
    let modifiers = battle.modifiers.as_ref()?;
    Some(wire::DromeHazards {
        selected: modifiers.selected().map(|kind| match kind {
            DromeModifier::Somersault => 1,
            DromeModifier::GoingDownWithMe => 2,
            DromeModifier::ExplodingCorpses => 3,
            DromeModifier::ThatEscalatedQuickly => 4,
            DromeModifier::TheFloorIsLava => 5,
            DromeModifier::BeamMeUp => 6,
            DromeModifier::TankedUp => 7,
            DromeModifier::SownSorrow => 8,
            DromeModifier::BadRoots => 9,
        }),
        observed_at_micros: now,
        entries: modifiers
            .hazards
            .iter()
            .filter(|hazard| !battle.preparing && hazard.expires_at_micros > now)
            .cloned()
            .collect(),
    })
}
