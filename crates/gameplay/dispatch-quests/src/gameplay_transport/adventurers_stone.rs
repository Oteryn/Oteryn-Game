//! Carried Adventurer's Stone admission and its paired Guild return.

use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::quest_state::adventurers_stone::GuildStoneTravel;
use crate::foundation::{
    CommandId, CommandRef, ExactActorRef, GameSessionId, MovementLocalPosition,
};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::overlay::TilePos;
use crate::map::view::MapFacts;
use oteryn_gameplay_dispatch_core::gameplay_transport::adventurers_stone::{StoneMove, TRAVEL};
use oteryn_protocol_oteryn::world_object::UseDisposition;

// Crystal 201189f8 data-global/scripts/actions/adventurers_guild/adventurers_stone.lua:5-22,96.
// Tibia Fandom, Adventurer's Stone: use from a city temple. Depot use is disabled.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdventurersStoneContent {
    #[serde(rename = "source")]
    pub _source: &'static str,
    pub arrival: (i32, i32, i16),
    pub temples: [(u32, i16, [i32; 4]); 17],
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static STONE: std::sync::LazyLock<AdventurersStoneContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/movement/adventurers-stone.json"
    ))
    .expect("invalid adventurers stone content")
});

#[test]
pub fn adventurers_stone_content_invariants() {
    assert_eq!(STONE.temples.len(), 17);
    assert!(STONE.temples.windows(2).all(|w| w[0].0 < w[1].0));
}

pub fn tile(at: MovementLocalPosition) -> Option<TilePos> {
    Some(TilePos {
        x: u16::try_from(at.x).ok()?,
        y: u16::try_from(at.y).ok()?,
        floor: i8::try_from(at.floor.checked_neg()?).ok()?,
    })
}

/// Every end of a travel that leaves the player where they stand names its stage.
pub fn report_stone_move(stage: &'static str, cause: &str) {
    oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
        "event=guild_stone_move_unfinished stage={stage} cause={cause}"
    ));
}

pub fn movement_cause(error: &crate::movement::MovementError) -> &'static str {
    match error {
        crate::movement::MovementError::Blocked => "blocked",
        _ => "refused",
    }
}

pub fn unfinished<T>(stage: &'static str, cause: &str) -> Option<T> {
    report_stone_move(stage, cause);
    None
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub fn refuse_stone(&self, session: GameSessionId) -> UseDisposition {
        self.states
            .chat
            .push_quest_feedback(session, TRAVEL.refusal);
        UseDisposition::NotPossible
    }

    // The carried-item caller already holds the spell lane and proved the exact item.
    pub async fn use_adventurers_stone(
        &self,
        actor: ExactActorRef,
        command: oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand,
        fence: CurrentCharacterItemFence,
        item: [u8; 16],
    ) -> Result<UseDisposition, UseDisposition> {
        let session = command.game_session_id;
        let map = self
            .bundle_map()
            .ok_or_else(|| self.refuse_stone(session))?;
        if !matches!(
            fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Channel { .. }
        ) || !self.host.refresh_pvp_locks_for_use(actor, session).await
        {
            return Err(self.refuse_stone(session));
        }
        let fight = self.host.combat_lock_fact(actor, session).await;
        let (expected, town) = {
            let (runtime, states) =
                oteryn_gameplay_dispatch_core::gameplay_transport::lock_runtime_and_spell_states(
                    &self.runtime,
                    &self.states.spell_states,
                )
                .await;
            let expected = runtime
                .read_actor_position(actor)
                .map_err(|_| UseDisposition::Rejected)?;
            let at = expected.position();
            let source = tile(at).ok_or_else(|| self.refuse_stone(session))?;
            let zones = self.movement_cells().spell_tiles().lookup(
                self.movement_cells().scope(),
                crate::content::LogicalCell {
                    x: at.x,
                    y: at.y,
                    z: i32::from(at.floor),
                },
            );
            let town =
                STONE
                    .temples
                    .iter()
                    .find_map(|&(town, floor, [left, top, right, bottom])| {
                        (floor == at.floor
                            && (left..=right).contains(&at.x)
                            && (top..=bottom).contains(&at.y))
                        .then_some(town)
                    });
            if fight.pve_in_fight_until.is_some()
                || oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::locks::logout_blocked(&states, actor, session, self.owner_now())
                || oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::locks::pz_blocked(&states, actor, session, self.owner_now())
                || map.facts.house_tile(source)
                || !zones.is_ok_and(|zone| zone.flags().protection_zone)
            {
                return Err(self.refuse_stone(session));
            }
            let town = town
                .filter(|town| {
                    map.overlay
                        .base()
                        .subareas
                        .town(*town)
                        .is_some_and(|area| area.temple.is_some())
                })
                .ok_or_else(|| self.refuse_stone(session))?;
            (expected, town)
        };
        let id = CommandId::new(command.command_id).map_err(|_| UseDisposition::Rejected)?;
        if self
            .host
            .commit_stone_move(
                map,
                StoneMove {
                    actor,
                    fence,
                    command: CommandRef::new(session, id),
                    expected,
                    destination: MovementLocalPosition {
                        x: STONE.arrival.0,
                        y: STONE.arrival.1,
                        floor: STONE.arrival.2,
                    },
                    travel: GuildStoneTravel::Enter { item, town },
                },
            )
            .await
            .is_none()
        {
            // An unresolved travel keeps its pending record: the USE still terminalises
            // here, so a reconnect stays resumable, and the join or the next movement
            // installs the committed landing before any capture.
            if oteryn_gameplay_dispatch_core::gameplay_transport::pending_holder_busy()
                || self.states.guild_stone_moves.held(session)
            {
                return Err(UseDisposition::Rejected);
            }
            return Err(self.refuse_stone(session));
        }
        Ok(UseDisposition::Committed)
    }
}
