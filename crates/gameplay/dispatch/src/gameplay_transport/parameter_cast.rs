//! Explicit candidate parameter caster on the actual Channel/Character owners.
//! The original normalized v2 intent and private result survive unknown COMMIT.
#![allow(
    dead_code,
    reason = "spell import candidate; awaits its production owner caller"
)]
use super::ChannelSpellStates;
use super::native_combat_cast::UnresolvedSpellCommit;
use crate::durability::spell_items_abi::*;
use crate::durability::spell_owner_commit::SpellLanePermit;
#[cfg(test)]
use crate::foundation::MovementLocalPosition;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
#[cfg(test)]
use oteryn_protocol_oteryn::actor_spell::SpellCastDisposition;
use oteryn_protocol_oteryn::actor_spell_v2::*;
#[cfg(test)]
use oteryn_simulation_determinism::SemanticTimeMicros;
#[cfg(test)]
use sha2::Digest;
use tokio::sync::MutexGuard;

pub use oteryn_gameplay_spell_rules::parameter_cast::{named_player_spell, native_key};

pub use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::parameter_cast::PreparedParameterCast;
use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::parameter_cast::ParameterCastPass;
#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::parameter_cast::{
    nonce, prepare_find_fiend,
};
pub use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::parameter_cast::{restore_parked_parameter};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::parameter_cast::ParameterCastDispatch;
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::parameter_cast::FIND_FIEND_RETRY_BARRIER;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::parameter_cast::source_feedback;

impl super::super::ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn lock_spell_cast_owners(
        &self,
        needs_objects: bool,
    ) -> (
        MutexGuard<'_, ChannelRuntimeV1>,
        MutexGuard<'_, ChannelSpellStates>,
        Option<MutexGuard<'_, crate::world_runtime::LocalObjectRuntime>>,
    ) {
        loop {
            let runtime = self.runtime.lock().await;
            let Ok(states) = self.states.spell_states.try_lock() else {
                drop(runtime);
                drop(self.states.spell_states.lock().await);
                continue;
            };
            if !needs_objects {
                return (runtime, states, None);
            }
            if let Ok(objects) = self.door.try_lock() {
                return (runtime, states, Some(objects));
            }
            // Preserve the owner lock order while waiting outside the Channel turn.
            drop(states);
            drop(runtime);
            drop(self.door.lock().await);
        }
    }

    pub(in crate::gameplay_transport) async fn reconcile_pending_parameters_for_control_loss<
        A: super::super::spell_access_facts::CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        access: &A,
    ) -> Option<ParameterCastDispatch> {
        self.combat()
            .reconcile_pending_parameters_for_control_loss(actor, session, access)
            .await
    }
    /// The resolver of a parameter attempt parked in `unresolved` (ARCH-SPELL-LOCK-2 §1.6): the
    /// writer's retained retry path with the original attempt. An attempt the pass does not
    /// install or release goes back into `unresolved`. The caller moved the attempt into the
    /// caster's marker.
    pub(in crate::gameplay_transport) async fn resolve_parked_parameter(
        &self,
        permit: &mut SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> &'static str {
        let original = super::PendingSpellMarker::take_original(
            &mut self.states.spell_states.lock().await.pending_parameters,
            actor,
            session,
        );
        let Some((command, intent)) = original else {
            return "consumed";
        };
        let access = self.refresh_spell_access(actor, session).await;
        let dispatch = self
            .cast_parameters_inner(
                actor,
                session,
                command,
                &intent,
                &access,
                ParameterCastPass::Retained(permit),
            )
            .await;
        let leftover = {
            let mut states = self.states.spell_states.lock().await;
            super::PendingSpellMarker::take_attempt(&mut states.pending_parameters, actor, session)
        };
        if let Some(attempt) = leftover {
            permit
                .open_commit_window(attempt, UnresolvedSpellCommit::park_parameter)
                .park();
        }
        super::native_combat_cast::dispatch_outcome_token(&dispatch.cast)
    }
    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn cast_parameters<
        A: super::super::spell_access_facts::CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: &ParameterSpellCastIntent,
        access: &A,
    ) -> ParameterCastDispatch {
        self.combat()
            .cast_parameters(actor, session, command_id, intent, access)
            .await
    }

    pub(in crate::gameplay_transport) async fn cast_parameters_at<
        A: super::super::spell_access_facts::CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: &ParameterSpellCastIntent,
        access: &A,
        fiend_origin: Option<crate::foundation::MovementPositionSnapshot>,
    ) -> ParameterCastDispatch {
        self.combat()
            .cast_parameters_at(actor, session, command_id, intent, access, fiend_origin)
            .await
    }
    pub(in crate::gameplay_transport) async fn cast_parameters_inner<
        A: super::super::spell_access_facts::CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: &ParameterSpellCastIntent,
        access: &A,
        cast_pass: ParameterCastPass<'_>,
    ) -> ParameterCastDispatch {
        self.combat()
            .cast_parameters_inner(actor, session, command_id, intent, access, cast_pass)
            .await
    }
}
#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    #[test]
    fn replay_binding_distinguishes_same_spell_different_player_text() {
        let a = decode_parameter_spell_cast_intent(&[
            8, 2, 18, 4, 8, 1, 16, 1, 26, 3, b'B', b'o', b'b',
        ])
        .unwrap();
        let mut b = a.clone();
        b.parameter = Some("Bobby".into());
        assert_ne!(
            encode_parameter_spell_cast_intent(&a).unwrap(),
            encode_parameter_spell_cast_intent(&b).unwrap()
        );
        let (_runtime, actor, session) =
            crate::gameplay_transport::actor_spell::tests::runtime_with_player(90);
        assert_ne!(
            nonce(
                b"parameter-test",
                actor,
                session,
                1,
                &encode_parameter_spell_cast_intent(&a).unwrap()
            ),
            nonce(
                b"parameter-test",
                actor,
                session,
                1,
                &encode_parameter_spell_cast_intent(&b).unwrap()
            )
        );
    }
    #[test]
    fn exact_source_cancel_feedback_and_unknown_reason_refusal() {
        let ambiguous = source_feedback("name_is_ambiguous", Some("poff"))
            .unwrap()
            .unwrap();
        assert_eq!(ambiguous.text, "Player name is ambiguous.");
        assert_eq!(ambiguous.effect, PrivateSpellEffect::Poff);
        let protected = source_feedback("exiva_protected", None).unwrap().unwrap();
        assert_eq!(
            protected.text,
            "The character you are trying to find with Exiva is currently protected from your spell."
        );
        assert_eq!(protected.effect, PrivateSpellEffect::None);
        assert!(source_feedback("unqualified_source_message", None).is_err());
    }
    #[test]
    fn find_fiend_uses_tibiawiki_far_threshold() {
        use crate::content::creature_policy::CompiledCreaturePolicies;
        use crate::content::native_gameplay::callback_native_policy_fixture_at;
        let (mut runtime, actor, _) =
            crate::gameplay_transport::actor_spell::tests::runtime_with_capacity(90, 16);
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../content/spells.manifest.json");
        let fixture = callback_native_policy_fixture_at(&manifest).unwrap();
        let policy = fixture
            .policies()
            .policies()
            .iter()
            .find(|policy| policy.forge_difficulty.is_some())
            .unwrap()
            .as_ref()
            .clone();
        let spawn = (
            (275, 0, 0),
            60_000,
            policy.definition_key.clone(),
            u64::try_from(policy.maximum_health).unwrap(),
            false,
        );
        runtime
            .install_companion_policies(
                CompiledCreaturePolicies::from_active_artifact(
                    runtime.content_pin().server_artifact_digest(),
                    vec![policy],
                )
                .unwrap(),
            )
            .unwrap();
        runtime
            .begin_activation_spawn_sources(vec![(vec![spawn], 5_000)])
            .unwrap();
        runtime.realize_activation_spawn_window(0).unwrap();
        let selected_at = std::time::Duration::from_mins(1).as_micros() as u64;
        runtime
            .drive_spawn_respawns(selected_at, |_, _| false)
            .unwrap();

        let origin = MovementLocalPosition {
            x: 0,
            y: 0,
            floor: 0,
        };
        runtime
            .initialize_pinned_test_position(actor, origin)
            .unwrap();
        let caster = runtime.read_actor_position(actor).unwrap().position();
        let now = SemanticTimeMicros::from_micros(selected_at);
        for (caster, expected, threshold, difficulty) in [
            (caster, "The monster is far to the east.", None, "Unknown"),
            (
                MovementLocalPosition { x: -1, ..caster },
                "The monster is very far to the east.",
                Some(500),
                "Easy",
            ),
        ] {
            let result = prepare_find_fiend(&runtime, caster, now, None, threshold).unwrap();
            assert_eq!(result.disposition, SpellCastDisposition::Cast);
            let feedback = result.feedback.unwrap();
            assert_eq!(feedback.effect, PrivateSpellEffect::MagicBlue);
            assert_eq!(
                feedback.text,
                format!(
                    "{expected} Be prepared to find a creature of difficulty level \"{difficulty}\"."
                )
            );
        }
    }

    /// MAGIC-CAST-1: on a bundle World (no fixture room, the combat room is the entry room's
    /// bundle view) locate messages and vertical moves read the combat room. House access stays
    /// closed; on a fixture World every parameter cast reads the fixture room.
    #[test]
    fn bundle_world_opens_locate_message_and_vertical_move() {
        use crate::gameplay_transport::SeamRooms;
        use crate::map::spell_tiles::tests::{id, world as bundle_world};
        let world = bundle_world();
        let world_id = crate::foundation::WorldId::decode(&id(1)).unwrap();
        let entry = crate::content::qualify_native_entry_room(world_id).unwrap();
        let start = world.start();
        let view = entry
            .bundle_view(
                world.movement_cells(entry.movement_cells()).unwrap(),
                world.frame_binding_digest(world_id),
                world.map_revision_digest(),
                crate::content::NativeEntryStart {
                    x: i32::from(start.x),
                    y: i32::from(start.y),
                    floor: -i16::from(start.floor),
                },
            )
            .unwrap();
        let bundle = SeamRooms::new(None, Some(&view));
        for key in ["locate_message", "vertical_move"] {
            assert!(std::ptr::eq(
                bundle.gate_parameter_cast(key).unwrap(),
                &view
            ));
        }
        for key in ["house_access", ""] {
            assert!(bundle.gate_parameter_cast(key).is_none(), "{key}");
        }
        let fixture = SeamRooms::new(Some(&entry), Some(&entry));
        for key in ["locate_message", "house_access", "vertical_move"] {
            let fixture = fixture.gate_parameter_cast(key).unwrap();
            assert!(std::ptr::eq(fixture, &entry), "{key}");
        }
    }
}
