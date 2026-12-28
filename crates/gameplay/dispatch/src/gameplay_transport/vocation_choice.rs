//! D1103: Dawnport NPC confirmation through the existing Character build writer.
//!
//! The request builder preserves cumulative progress. The native caller uses the admitted
//! per-session NPC conversation, saves actual pending training, reads current build/stance,
//! retains one occurrence and commits through the Character revision slot. A historical
//! receipt never substitutes for independently current session/actor authority.
//! Dawnport caps remain specifically unqualified; no cap,
//! departure destination or world-start coordinate is inferred here.

#[cfg(test)]
use crate::durability::character_build::BuildFormula;
#[cfg(test)]
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState,
};
#[cfg(test)]
use crate::durability::character_progression::CharacterProgressionError;

// D1103 native owner composition in gameplay_transport.
#[cfg(test)]
use crate::domain::CharacterId;
use crate::durability::DurabilityError;
#[cfg(test)]
use crate::durability::DurabilityRoot;
#[cfg(test)]
use crate::durability::character_build::BuildCommitOutcome;
#[cfg(test)]
use crate::durability::character_build::NO_VOCATION;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::gameplay_transport::ComposedFreshAdmission;
#[cfg(test)]
use crate::gameplay_transport::chat_intent::ChatRuntime;
use crate::gameplay_transport::npc_command::NpcTalkOutcome;
#[cfg(test)]
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::npc_service::NpcTalkIntent;
#[cfg(test)]
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

#[cfg(test)]
pub use oteryn_gameplay_content::content::npc_catalogue::DAWNPORT_CHOICE_NPC;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::vocation_choice::RetainedNpcVocation;
pub use oteryn_gameplay_dispatch_progression::gameplay_transport::vocation_choice::commit_retained_npc_vocation;
pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::vocation_choice::same_authority;
#[cfg(test)]
pub use oteryn_gameplay_dispatch_progression::gameplay_transport::vocation_choice::vocation_choice_request;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn npc_vocation_fence(
        &self,
        session: GameSessionId,
    ) -> Result<Option<CurrentCharacterGameplayFence>, DurabilityError> {
        self.progression().npc_vocation_fence(session).await
    }

    pub async fn finish_npc_vocation_choice(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        intent: &NpcTalkIntent,
        fallback: NpcTalkOutcome,
    ) -> NpcTalkOutcome {
        self.progression()
            .finish_npc_vocation_choice(actor, session, intent, fallback)
            .await
    }
}
// Exercise the existing request cases against this actual private adapter.
#[cfg(test)]
#[path = "../../../../../apps/game-server/tests/support/dawnport_vocation_cases.rs"]
mod dawnport_vocation_cases;
#[cfg(test)]
mod dawnport_native_receipt_postgres {
    //! Durable qualification of the existing choice adapter, not native NPC admission.
    //! The fixture has no stance; no unknown stance-fit, island or departure rule is inferred.
    //! Training is committed through the real sequencer before current build/stance are read.

    use crate::{domain, durability};

    use crate::bestiary_postgres_harness;

    use crate::gameplay_transport::vocation_choice::{
        RetainedNpcVocation, commit_retained_npc_vocation, vocation_choice_request,
    };

    use bestiary_postgres_harness::{
        CHARACTER, Harness, TestResult, configured_admin, debug, fence, id, runtime,
    };
    use domain::CharacterId;
    use durability::DurabilityRoot;
    use durability::character_build::{
        BuildCause, BuildChangeRequest, BuildCommitOutcome, BuildFormula, BuildOccurrence,
        DurableBuildState, MAX_BUILD_LEVEL, MIN_SKILL_LEVEL, NO_VOCATION, cumulative_progress,
    };
    use durability::character_progression::CharacterProgressionError;
    use durability::character_revision_sequencer::CharacterRevisionSequencer;

    /// Synthetic formula data exercises re-levelling of all eight families. It is not a
    /// qualified Reference formula or evidence for native Dawnport availability.
    struct Table;

    impl BuildFormula for Table {
        fn required(&self, vocation: &str, family: usize, level: u16) -> Option<u64> {
            let floor = if family == 0 { 0 } else { MIN_SKILL_LEVEL };
            if family > 7 || !(floor + 1..=MAX_BUILD_LEVEL).contains(&level) {
                return None;
            }
            let base = match vocation {
                NO_VOCATION => 100,
                "knight" => 50,
                _ => return None,
            };
            Some(base * (family as u64 + 1))
        }

        fn digest(&self) -> [u8; 32] {
            [7; 32]
        }

        fn content_revision(&self) -> &str {
            "content-1"
        }
    }

    fn assert_progress_preserved(before: &DurableBuildState, after: &DurableBuildState) {
        let old = std::iter::once(before.magic()).chain(before.skills());
        let new = std::iter::once(after.magic()).chain(after.skills());
        for (family, ((old_level, old_progress), (new_level, new_progress))) in
            old.zip(new).enumerate()
        {
            let floor = if family == 0 { 0 } else { MIN_SKILL_LEVEL };
            assert_eq!(
                cumulative_progress(old_level, old_progress, floor, |level| {
                    Table.required(before.vocation(), family, level)
                }),
                cumulative_progress(new_level, new_progress, floor, |level| {
                    Table.required(after.vocation(), family, level)
                }),
                "family {family}"
            );
        }
    }

    #[test]
    fn native_npc_receipt_core_preserves_training_and_replays_after_reopen() -> TestResult {
        let Some(admin) = configured_admin() else {
            return Ok(());
        };
        runtime()?.block_on(async move {
            let harness = Harness::create(admin, "dawnport_choice", true).await?;
            let seal = harness.recovery.seal_current().map_err(debug)?;
            let authority = harness
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let character = CharacterId::from_bytes(id(CHARACTER)).map_err(debug)?;
            let sequencer = CharacterRevisionSequencer::new();
            let mut slot = sequencer.acquire(character).await;
            let seed = harness
                .root
                .read_character_build_state(&authority, character)
                .await
                .map_err(debug)?;
            let trained = DurableBuildState::new(NO_VOCATION, (3, 17), [(12, 3); 7]).map_err(debug)?;
            let training = BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(80)).map_err(debug)?,
                cause: BuildCause::Training,
                before: seed.clone(),
                after: trained.clone(),
                pruned_stance: None,
            };
            let outcome = slot
                .commit_build(
                    &harness.root,
                    &authority,
                    &harness.node,
                    fence(1)?,
                    training,
                    &Table,
                    None,
                )
                .await
                .map_err(debug)?;
            assert!(matches!(outcome, BuildCommitOutcome::Committed(_)));

            // A pre-flush build cannot discard the newly committed training, even with the
            // current revision. This negative changes only the build predecessor.
            let occurrence = BuildOccurrence::from_bytes(id(81)).map_err(debug)?;
            let stale =
                vocation_choice_request(occurrence, seed, "knight", &Table, None).map_err(debug)?;
            let outcome = slot
                .commit_build(
                    &harness.root,
                    &authority,
                    &harness.node,
                    fence(2)?,
                    stale,
                    &Table,
                    None,
                )
                .await;
            assert!(matches!(
                outcome,
                Err(CharacterProgressionError::BuildStateMismatch)
            ));
            assert_eq!(harness.root_revision().await?, "2");
            assert_eq!(harness.count("game_character_build_receipts").await?, 1);

            let before = harness
                .root
                .read_character_build_state(&authority, character)
                .await
                .map_err(debug)?;
            let stance = harness
                .root
                .read_character_stance(&authority, character)
                .await
                .map_err(debug)?;
            assert_eq!(before, trained);
            assert_eq!(stance, Default::default());
            let choice =
                vocation_choice_request(occurrence, before, "knight", &Table, None).map_err(debug)?;
            let retained = RetainedNpcVocation {
                fence: fence(2)?,
                request: choice.clone(),
                formula_digest: Table.digest(),
            };
            let receipt = commit_retained_npc_vocation(
                &mut slot,
                &harness.root,
                &authority,
                &harness.node,
                &retained,
                &Table,
            )
            .await
            .map_err(debug)?;
            assert_eq!(receipt.original_character_revision.get(), 2);
            assert_eq!(receipt.committed_character_revision.get(), 3);
            assert_eq!(receipt.before, trained);
            assert_eq!(receipt.after, choice.after);
            assert_ne!(receipt.before.magic(), receipt.after.magic());
            assert_progress_preserved(&receipt.before, &receipt.after);
            drop(slot);
            drop(authority);

            // A new root and sequencer have no cached cursor or choice state. Admission verifies
            // the persisted chain; reconcile recovers a response lost after the original commit.
            let restarted = DurabilityRoot::connect_test_runtime(&harness.database.url)?;
            assert!(restarted.maintain_ready_once().await?);
            let reopened = restarted
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            assert_eq!(
                restarted
                    .reconcile_character_build(&reopened, occurrence)
                    .await
                    .map_err(debug)?,
                Some(receipt.clone())
            );
            let sequencer = CharacterRevisionSequencer::new();
            let mut slot = sequencer.acquire(character).await;
            let replay = commit_retained_npc_vocation(
                &mut slot,
                &restarted,
                &reopened,
                &harness.node,
                &retained,
                &Table,
            )
            .await
            .map_err(debug)?;
            assert_eq!(replay, receipt);
            assert_eq!(
                restarted
                    .read_character_build_state(&reopened, character)
                    .await
                    .map_err(debug)?,
                receipt.after
            );
            // The same occurrence with a changed intent conflicts, including after reopen.
            let mut conflicting = choice;
            conflicting.pruned_stance = Some("guard".into());
            let conflicting = RetainedNpcVocation {
                request: conflicting,
                ..retained
            };
            let outcome = commit_retained_npc_vocation(
                &mut slot,
                &restarted,
                &reopened,
                &harness.node,
                &conflicting,
                &Table,
            )
            .await;
            assert!(matches!(
                outcome,
                Err(CharacterProgressionError::ConflictingOccurrence)
            ));
            assert_eq!(harness.root_revision().await?, "3");
            assert_eq!(harness.count("game_character_build_receipts").await?, 2);
            let choices: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_character_build_receipts WHERE cause = 'vocation_choice'",
            )
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!(choices, 1);
            assert_eq!(harness.count("game_character_stance_receipts").await?, 0);
            assert_eq!(
                restarted
                    .read_character_stance(&reopened, character)
                    .await
                    .map_err(debug)?,
                stance
            );
            drop(slot);
            drop(reopened);
            drop(seal);
            harness.cleanup().await
        })
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[allow(clippy::expect_used, reason = "native NPC owner fixture")]
mod current_npc_owner_tests {
    use super::*;
    use crate::foundation::{MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements};
    use crate::gameplay_transport::actor_spell::tests::runtime_with_capacity;
    use crate::gameplay_transport::npc_command::NpcConversations;
    use crate::gameplay_transport::npc_talk::NpcTalkBook;
    use oteryn_simulation_determinism::SemanticTimeMicros;
    use std::sync::Arc;

    #[test]
    fn dispatched_choice_rechecks_current_npc_generation_engagement_and_owner() {
        let (mut runtime, actor, session) = runtime_with_capacity(0x72, 3);
        runtime
            .initialize_first_entry_position(actor)
            .expect("position");
        let at = runtime
            .read_actor_position(actor)
            .expect("position")
            .position();
        runtime
            .place_npcs(
                &NpcPlacementTable {
                    npcs: vec![NpcPlacements {
                        key: DAWNPORT_CHOICE_NPC.into(),
                        placements: vec![NpcPlacement {
                            floor: -i8::try_from(at.floor).expect("floor"),
                            x: u16::try_from(at.x + 1).expect("x"),
                            y: u16::try_from(at.y).expect("y"),
                            direction: MovementFacing::South,
                        }],
                    }],
                },
                |_| true,
                true,
            )
            .expect("native NPC");
        let placed = runtime.visible_entities().npcs[0];
        let npc = EntityRef {
            identity: placed.actor.placement_identity(),
            generation: placed.generation,
        };
        let chat = ChatRuntime::default();
        chat.admit(
            session,
            "Dawnport candidate",
            SemanticTimeMicros::from_micros(1),
        );
        chat.set_npc_service(session);
        chat.install_npc_talk(Arc::new(NpcTalkBook::default()));
        let conversations = NpcConversations::default();
        for (text, now) in [("hi", 1), ("knight", 300_000), ("yes", 600_000)] {
            let outcome = conversations.talk_in(
                &chat,
                &runtime,
                actor,
                session,
                &NpcTalkIntent {
                    npc_actor: npc,
                    text: text.into(),
                },
                SemanticTimeMicros::from_micros(now),
                None,
            );
            assert_eq!(outcome.disposition, NpcIntentDisposition::Ok);
        }
        let choice = conversations
            .dawnport_choice(session)
            .expect("dispatched choice");
        let current = oteryn_gameplay_npc::vocation_choice::current_npc_owner;
        assert!(current(&runtime, actor, session, &choice, &chat));
        let mut stale = choice.clone();
        stale.npc.generation += 1;
        assert!(!current(&runtime, actor, session, &stale, &chat));
        assert!(chat.end_engagement(session, placed.actor));
        assert!(!current(&runtime, actor, session, &choice, &chat));
        chat.converse(session, |engaged| *engaged = Some(placed.actor))
            .expect("reengagement");
        assert!(current(&runtime, actor, session, &choice, &chat));
        runtime.retire_owner_cycle();
        assert!(!current(&runtime, actor, session, &choice, &chat));
    }
}
