//! Physical mould USE and vat STEP on the retained winterberry cellar tiles.

use crate::durability::quest_state::QuestTransitionOutcome;
use crate::durability::quest_world_callback::QuestWorldContext;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::world_event::vintage;
use crate::durability::world_event::vintage::{Action, Handover, Source};
use crate::foundation::{
    CommandId, CommandRef, ExactActorRef, GameSessionId, MovementPositionSnapshot,
};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::gameplay_transport::quest_callbacks::{hex, step_command};
use crate::map::boot::BundleMap;
use crate::map::overlay::TilePos;
use crate::map::view::MapFacts;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{UseCommand, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::native;
use oteryn_gameplay_dispatch_core::gameplay_transport::world_map::MapObjectTarget;
use oteryn_protocol_oteryn::world_object::UseDisposition;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn use_vintage_mould(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &BundleMap,
        target: &MapObjectTarget<()>,
        tool: Option<([u8; 16], &str)>,
    ) -> Option<UseOutcome> {
        let at = target.pos;
        let z = u16::from(at.floor.unsigned_abs());
        let mould = vintage::mould(at.x, at.y, z);
        if !mould && !vintage::vat(at.x, at.y, z) {
            return None;
        }
        let tile = map.overlay.base().tile(at.x, at.y, at.floor)?;
        let id = tile
            .ids()
            .iter()
            .zip(tile.depths())
            .filter(|(_, depth)| **depth == 0)
            .nth(usize::from(target.ordinal))?
            .0;
        let appearance = map.facts.base_entry(at, target.ordinal, *id)?.appearance_id;
        let (selected_item, definition) = tool?;
        let cell = [at.x, at.y, z];
        let placement = target.placement_key;
        let (action, source) = if mould {
            if appearance != CELLAR_GATES.mould || definition != vintage::BERRIES {
                return None;
            }
            (
                Action::Deposit,
                Source::Mould {
                    cell,
                    placement,
                    selected_item: Some(selected_item),
                },
            )
        } else {
            (
                vintage::supply_action(appearance, definition)?,
                Source::Supply {
                    cell,
                    placement,
                    appearance,
                    selected_item,
                },
            )
        };
        // A character outside this year's world event may still work the mould for the quest.
        // A busy holder is not an answer: both reads wait for it within the command window.
        let budget =
            oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(
                self.root,
            );
        if mould
            && let Ok(Some(fence)) = self
                .current_quest_fence_within(&budget, command.game_session_id)
                .await
            && matches!(
                budget
                    .retry_durability("vintage_cellar_admitted", || self
                        .root
                        .vintage_cellar_admitted(fence, self.reset_epoch))
                    .await,
                Ok(false)
            )
        {
            return None;
        }
        let outcome = async {
            let permit = self.host.spell_lane_permit().await.ok()?;
            let session = command.game_session_id;
            let expected = self.runtime.lock().await.read_actor_position(actor).ok()?;
            let from = native(expected.position())?;
            if from.floor != at.floor || from.x.abs_diff(at.x) > 1 || from.y.abs_diff(at.y) > 1 {
                return Some(UseDisposition::TooFar);
            }
            let request = CommandRef::new(session, CommandId::new(command.command_id).ok()?);
            let committed = self
                .work_vintage(
                    &permit,
                    actor,
                    expected,
                    (request, action, source),
                    command.item_fence,
                )
                .await;
            Some(if committed {
                UseDisposition::Committed
            } else {
                UseDisposition::NotPossible
            })
        }
        .await;
        Some(UseOutcome {
            disposition: outcome.unwrap_or(UseDisposition::Rejected),
            ..UseOutcome::rejected()
        })
    }

    pub async fn step_vintage_gate(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        entered: MovementPositionSnapshot,
    ) -> MovementPositionSnapshot {
        let Some(at) = native(entered.position()) else {
            return entered;
        };
        let to = match (at.x, at.y, at.floor) {
            gate if gate == CELLAR_GATES.entrance => {
                let budget = oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(self.root);
                let Ok(Some(fence)) = self.current_quest_fence_within(&budget, session).await
                else {
                    return entered;
                };
                if !budget
                    .retry_durability("vintage_cellar_admitted", || {
                        self.root.vintage_cellar_admitted(fence, self.reset_epoch)
                    })
                    .await
                    .unwrap_or(false)
                {
                    return entered;
                }
                TilePos {
                    x: CELLAR_GATES.inside.0,
                    y: CELLAR_GATES.inside.1,
                    floor: CELLAR_GATES.inside.2,
                }
            }
            gate if gate == CELLAR_GATES.exit => TilePos {
                x: CELLAR_GATES.outside.0,
                y: CELLAR_GATES.outside.1,
                floor: CELLAR_GATES.outside.2,
            },
            _ => return entered,
        };
        self.commit_callback_portal(permit, actor, session, entered, (at, to), None, || true)
            .await
    }

    pub async fn tread_vintage_vat(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        entered: MovementPositionSnapshot,
    ) {
        let Some(at) = native(entered.position()) else {
            return;
        };
        let z = u16::from(at.floor.unsigned_abs());
        if !vintage::vat(at.x, at.y, z) {
            return;
        }
        let Some(command) = step_command(actor, session, entered.revision(), self.reset_epoch)
        else {
            return;
        };
        let source = Source::Vat {
            cell: [at.x, at.y, z],
        };
        let _ = self
            .work_vintage(
                permit,
                actor,
                entered,
                (command, Action::Tread, source),
                None,
            )
            .await;
    }

    pub async fn work_vintage(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        expected: MovementPositionSnapshot,
        (command, action, source): (CommandRef, Action, Source),
        item_fence: Option<crate::durability::item_transfer::CurrentCharacterItemFence>,
    ) -> bool {
        let session = command.game_session_id();
        let Some(catalogue) = &self.quest_catalogue else {
            return false;
        };
        let Ok(Some(first)) = self.current_quest_fence(session).await else {
            return false;
        };
        let mut slot = self.revision_sequencer.acquire(first.character_id).await;
        let Ok(Some(fence)) = self.current_quest_fence(session).await else {
            return false;
        };
        if first.item_fence() != fence.item_fence()
            || item_fence.is_some_and(|item| item != fence.item_fence())
        {
            return false;
        }
        let world = {
            let runtime = self.runtime.lock().await;
            let Ok(states) = self.states.spell_states.try_lock() else {
                return false;
            };
            if runtime.read_actor_position(actor) != Ok(expected)
                || (action == Action::Tread && !vintage::clear_for_treading(&runtime))
                || states.is_dead(actor)
                || !states.spell_idle(&runtime, actor, session)
                || !self.states.player_trades.physical_service(session)
                || !runtime
                    .player_control_facts(actor, session)
                    .is_ok_and(|facts| facts.control_loss.is_none())
                || !runtime
                    .bound_attacker_lease(actor, session)
                    .is_ok_and(|lease| {
                        lease.character_id().as_bytes() == fence.character_id.as_bytes()
                            && lease.generation() == fence.character_lease_generation
                    })
            {
                return false;
            }
            let pin = runtime.content_pin();
            QuestWorldContext {
                party: Vec::new(),
                map_revision: format!("sha256:{}", hex(&pin.map_revision_digest())),
                content_revision: format!("sha256:{}", hex(&pin.server_artifact_digest())),
                placement_context: pin.frame_binding_digest().to_vec(),
                reset_epoch: self.reset_epoch,
                actor_placement: actor.placement_identity(),
                movement_revision: expected.revision(),
            }
        };
        let result = slot
            .commit_vintage_handover(
                self.root,
                self.character,
                self.holder,
                fence,
                permit,
                Handover {
                    command,
                    action,
                    source,
                    world,
                },
                catalogue.clone(),
            )
            .await;
        drop(slot);
        let committed = matches!(
            result,
            Ok(QuestTransitionOutcome::Committed(_) | QuestTransitionOutcome::AlreadyCommitted(_))
        );
        if committed {
            self.refresh_quest_session(session, false).await;
        }
        committed
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CellarGates {
    pub entrance: (u16, u16, i8),
    pub exit: (u16, u16, i8),
    pub inside: (u16, u16, i8),
    pub outside: (u16, u16, i8),
    pub mould: u16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static CELLAR_GATES: std::sync::LazyLock<CellarGates> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/vintage-cellar.json"
    ))
    .expect("invalid vintage-cellar content")
});

#[test]
pub fn loads_cellar_gates() {
    assert!(CELLAR_GATES.inside != CELLAR_GATES.outside);
}
