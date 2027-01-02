//! Explicit mechanics-only fixture; never a production native-pool grant.
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::gameplay_transport::tibiadrome::walkable;
use oteryn_gameplay_dispatch_core::gameplay_transport::tibiadrome::Drome;
use oteryn_gameplay_dispatch_core::gameplay_transport::tibiadrome::modifiers::ModifierOwner;
use oteryn_gameplay_entities::runtime_actor_carrier::tibiadrome_modifiers::{
    DromeModifier, DromeModifierState,
};
use std::sync::atomic::Ordering;

pub fn mechanics_test_opponent(drome: &Drome, index: usize) -> Option<String> {
    let legacy_fixture = drome.mechanics_test_context.load(Ordering::Acquire)
        && !drome.mechanics_test_native_pool.load(Ordering::Acquire);
    legacy_fixture.then(|| {
        let pool = &crate::durability::arena_match::donor::OPPONENTS[0][..5];
        format!("oteryn:creature.{}", pool[index % pool.len()])
    })
}
pub fn context(
    _owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    _runtime: &ChannelRuntimeV1,
    _run: [u8; 16],
    _players: usize,
    _center: MovementLocalPosition,
) -> Option<ModifierOwner> {
    if _owner
        .states
        .tibiadrome
        .mechanics_test_context
        .load(std::sync::atomic::Ordering::Acquire)
    {
        // Explicit mechanics-only test grant; this proves no donor room/pool qualification.
        let room = (-12..=12)
            .flat_map(|dy| {
                (-12..=12).map(move |dx| MovementLocalPosition {
                    x: _center.x + dx,
                    y: _center.y + dy,
                    floor: _center.floor,
                })
            })
            .filter(|at| walkable(_owner, _runtime, *at))
            .collect();
        let selected = if _owner
            .states
            .tibiadrome
            .mechanics_test_hazards
            .load(std::sync::atomic::Ordering::Acquire)
        {
            [DromeModifier::TheFloorIsLava, DromeModifier::SownSorrow]
        } else {
            [
                DromeModifier::Somersault,
                DromeModifier::ThatEscalatedQuickly,
            ]
        };
        return DromeModifierState::new(selected, _run, _players, room, _owner.owner_now().get())
            .ok()
            .map(|state| ModifierOwner {
                state,
                pending: Vec::new(),
                ordinal: 0,
                melee_ordinal: 0,
                admission_size: None,
                hazards: Vec::new(),
            });
    }
    None
}
