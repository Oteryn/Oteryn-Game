//! Crystal 201189f data-global/scripts/raids/bosses/man_in_the_cave.lua.
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition, MovementPositionSnapshot,
};
use crate::gameplay_transport::host::{
    ChannelSpellStates, MovementHost, MovementOwner, PlayerDoorAccess, pz_blocked, tile_entries,
};

fn hole() -> MovementLocalPosition {
    let (x, y, floor) = CAVE_ROPE.hole;
    MovementLocalPosition { x, y, floor }
}
fn landing() -> MovementLocalPosition {
    let (x, y, floor) = CAVE_ROPE.landing;
    MovementLocalPosition { x, y, floor }
}

impl<H: MovementHost> MovementOwner<'_, '_, '_, '_, H> {
    pub fn man_in_the_cave_step(
        &self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        step: MovementPositionSnapshot,
        states: &ChannelSpellStates,
        now: u64,
    ) -> Option<MovementPositionSnapshot> {
        if step.position() != hole()
            || states.is_dead(actor)
            || !states.spell_idle(runtime, actor, session)
        {
            return None;
        }
        let map = self.host.bundle_map()?;
        let rooms = &self.rooms;
        let room = rooms.gate_monster_ai()?;
        self.active_generation?
            .qualify_published_world_context(room, runtime.content_pin())?;
        if !tile_entries(map, hole())?
            .entries
            .iter()
            .any(|(_, entry)| CAVE_ROPE.snow.contains(&entry.appearance_id))
        {
            return None;
        }
        let boss_present =
            runtime
                .positioned_melee_census()
                .ok()?
                .into_iter()
                .any(|(candidate, at, session)| {
                    let at = at.position();
                    session.is_none()
                        && at.floor == landing().floor
                        && (CAVE_ROPE.boss_x.0..=CAVE_ROPE.boss_x.1).contains(&at.x)
                        && (CAVE_ROPE.boss_y.0..=CAVE_ROPE.boss_y.1).contains(&at.y)
                        && runtime
                            .matches_live_creature_identity(candidate, CAVE_ROPE.boss.as_bytes())
                });
        if !boss_present {
            return None;
        }

        let blocker = crate::map::floor::BundleDoors(&map.facts);
        let access = PlayerDoorAccess {
            inner: &blocker,
            level: states
                .get(runtime, actor, session)
                .map(|state| state.character_facts().level),
            states: &self.states,
            session,
        };
        let blocked = pz_blocked(
            states,
            actor,
            session,
            oteryn_simulation_determinism::SemanticTimeMicros::from_micros(now),
        );
        let proof = crate::map::floor::prepare_quest_callback_teleport(
            runtime,
            &self.movement_cells,
            actor,
            session,
            step,
            landing(),
            blocked,
            &access,
        )
        .ok()?;
        let arrival = runtime.commit_source_step(proof).ok()?;
        let position = crate::map::overlay::TilePos {
            x: CAVE_ROPE.effect_tile.0,
            y: CAVE_ROPE.effect_tile.1,
            floor: CAVE_ROPE.effect_tile.2,
        };
        map.facts.emit_movement_effect(position, CAVE_ROPE.effect);
        let captured_name = self.states.chat.speaker_name(session).and_then(|name| {
            oteryn_protocol_oteryn::entity_names::EntityDisplayName::new(&name).ok()
        });
        map.facts
            .emit_movement_speech(crate::map::facts::MovementSpeech {
                speaker: actor,
                position,
                talk_type: 36,
                text: CAVE_ROPE.speech.into(),
                captured_name,
            });
        Some(arrival)
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CaveRope<'a> {
    hole: (i32, i32, i16),
    landing: (i32, i32, i16),
    boss_x: (i32, i32),
    boss_y: (i32, i32),
    snow: [u16; 2],
    boss: &'a str,
    speech: &'a str,
    effect_tile: (u16, u16, i8),
    effect: u16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static CAVE_ROPE: std::sync::LazyLock<CaveRope<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/movement/cave-rope.json"
    ))
    .expect("invalid cave-rope content")
});

#[test]
fn loads_cave_rope() {
    assert!(CAVE_ROPE.hole != CAVE_ROPE.landing);
}
