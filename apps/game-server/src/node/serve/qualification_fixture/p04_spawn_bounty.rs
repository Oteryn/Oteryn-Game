use crate::bestiary_postgres_harness::{Harness, TestResult, debug, fence};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::character_progression::ExperienceRewardOccurrence;
use crate::durability::quest_state::QuestCause;
use crate::durability::task_board::{TaskBoardCatalogue, TaskBoardCommand};
use crate::foundation::{
    ChannelRuntimeV1, CommandId, CommandRef, ExactActorRef, GameSessionId, OwnerDamageCommand,
};
use oteryn_gameplay_quests::quest::task_board::full::{
    BountyStatus, TaskBoardAction, TaskBoardCreature,
};
use std::sync::Arc;

const RAT: &str = "canary:creature/rat";

pub(super) struct SpawnBounty<'a> {
    harness: &'a Harness,
    catalogue: Arc<TaskBoardCatalogue>,
}

impl<'a> SpawnBounty<'a> {
    pub(super) async fn seed(
        harness: &'a Harness,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        room: &crate::content::QualifiedNativeEntryRoom,
        repetitions: u16,
    ) -> TestResult<Self> {
        let current = fence(1)?;
        let world = current.runtime_scope.world_id();
        let channel = current
            .runtime_scope
            .channel_id()
            .ok_or("Channel fixture")?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4) ON CONFLICT DO NOTHING")
            .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice())
            .execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
            .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice())
            .bind(room.compiled().server_digest().as_slice())
            .bind(room.compiled().client_digest().as_slice())
            .bind(room.frame_binding().digest().as_slice())
            .execute(&harness.pool).await?;
        sqlx::query("SELECT game_world_reset_initialize(encode($1,'hex')::uuid,$2,$3,$2,$4,$5,'TIBIA_SERVER_SAVE_BERLIN_06',1)")
            .bind(world.as_bytes().as_slice())
            .bind(room.compiled().server_digest().as_slice())
            .bind("p04-spawn-bounty-map")
            .bind(room.compiled().client_digest().as_slice())
            .bind(room.frame_binding().digest().as_slice())
            .execute(&harness.pool).await?;
        use crate::durability::character_build::{
            BuildCause, BuildChangeRequest, BuildOccurrence, NO_VOCATION, convert_vocation,
        };

        let before = harness
            .root
            .read_character_build_state(authority, current.character_id)
            .await
            .map_err(debug)?;
        assert_eq!(before.vocation(), NO_VOCATION);
        let formula = crate::spell::mana_training::CompiledTrainingFormula::from_profile(
            include_bytes!(
                "../../../../../../tools/content-schema/native-gameplay/build-training.json"
            ),
            "content-1",
        )
        .map_err(debug)?;
        let after = convert_vocation(&formula, &before, "knight").map_err(debug)?;
        println!("FIXTURE row=P04 spawn_bounty vocation=knight");
        harness
            .root
            .commit_character_build(
                authority,
                &harness.node,
                current,
                BuildChangeRequest {
                    occurrence: BuildOccurrence::from_bytes(super::fixture_occurrence(
                        current.character_id.as_bytes(),
                        "knight",
                        b"p04-spawn-bounty",
                    ))
                    .map_err(debug)?,
                    cause: BuildCause::VocationChoice,
                    before,
                    after,
                    pruned_stance: None,
                },
                &formula,
            )
            .await
            .map_err(debug)?;

        let fixture = Self {
            harness,
            catalogue: Arc::new(TaskBoardCatalogue {
                creatures: [RAT, "canary:creature/bat", "canary:creature/bug"]
                    .into_iter()
                    .map(|race| TaskBoardCreature {
                        race: race.into(),
                        bestiary_stars: 1,
                        experience: 5,
                        preyable: true,
                        prey_exclusive: false,
                    })
                    .collect(),
                items: Default::default(),
                gameplay_content_revision: "content-1".into(),
                progression: None,
                content_revision: String::new(),
                cosmetics: None,
            }),
        };
        let opened = fixture
            .write(
                authority,
                QuestCause::Command(CommandRef::new(current.game_session_id, CommandId::new(1)?)),
                TaskBoardAction::OpenBounty,
            )
            .await?;
        assert_eq!(opened.view.data.bounty.state, BountyStatus::Selection);
        assert_eq!(opened.view.data.bounty.offers.len(), 3);
        let mut rat_offers = opened
            .view
            .data
            .bounty
            .offers
            .iter()
            .filter(|offer| offer.race == RAT);
        let rat = rat_offers.next().ok_or("rat bounty offer absent")?;
        assert!(rat_offers.next().is_none());
        assert!((50..=100).contains(&rat.required));
        assert!(rat.required >= u32::from(repetitions));
        let selected = fixture
            .write(
                authority,
                QuestCause::Command(CommandRef::new(current.game_session_id, CommandId::new(2)?)),
                TaskBoardAction::SelectBounty { slot: rat.slot },
            )
            .await?;
        assert_eq!(selected.view.data.bounty.state, BountyStatus::Active);
        assert_eq!(
            selected.view.data.bounty.active.as_ref().map(|task| (
                &*task.race,
                task.required,
                task.current
            )),
            Some((RAT, rat.required, 0))
        );
        let revision: i64 = sqlx::query_scalar(
            "SELECT committed_character_revision::bigint FROM game_character_task_boards
             WHERE character_id=encode($1,'hex')::uuid AND cause_id=encode($2,'hex')::uuid AND cause_ordinal=2",
        ).bind(current.character_id.as_bytes().as_slice())
         .bind(current.game_session_id.as_bytes().as_slice())
         .fetch_one(&harness.pool).await?;
        assert!(revision >= 2);
        Ok(fixture)
    }

    async fn write(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        cause: QuestCause,
        action: TaskBoardAction,
    ) -> TestResult<crate::durability::task_board::TaskBoardCommit> {
        let id = fence(1)?.character_id;
        let revision: i64 = sqlx::query_scalar(
            "SELECT character_revision::bigint FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid"
        ).bind(id.as_bytes().as_slice()).fetch_one(&self.harness.pool).await?;
        let commit = self
            .harness
            .root
            .commit_task_board(
                authority,
                &self.harness.node,
                fence(u64::try_from(revision)?)?,
                TaskBoardCommand {
                    cause,
                    action,
                    payload_binding: Vec::new(),
                    fee_change: None,
                },
                Arc::clone(&self.catalogue),
                None,
            )
            .await
            .map_err(debug)?;
        if commit.refusal.is_some() || commit.replayed || commit.transition.is_none() {
            return Err(format!(
                "P04 Task Board writer did not commit a fresh transition: {commit:?}"
            )
            .into());
        }
        Ok(commit)
    }

    pub(super) fn kill(
        &self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        player: ExactActorRef,
        session: GameSessionId,
        sequence: u16,
    ) -> TestResult<ExperienceRewardOccurrence> {
        let health = runtime.companion_snapshot(target)?.health;
        let mut death = target.corpse_identity();
        death[6] = (death[6] & 0x0f) | 0x70;
        death[8] = (death[8] & 0x3f) | 0x80;
        let command = CommandRef::new(session, CommandId::new(u64::from(sequence))?);
        let damage = runtime
            .borrow_exact_actor_commit_at(u64::from(sequence))
            .commit_damage_for_bound_attacker(
                target,
                player,
                command,
                0,
                OwnerDamageCommand {
                    target: RAT.as_bytes(),
                    occurrence: &death,
                    binding: b"p04-spawn-bounty-hit",
                    damage: health,
                },
            )?;
        assert!(damage.applied && damage.health_after == 0);
        runtime.remove_test_actor(target)?;
        Ok(ExperienceRewardOccurrence::from_bytes(death).map_err(debug)?)
    }

    pub(super) async fn credit(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        occurrence: ExperienceRewardOccurrence,
        sequence: u16,
    ) -> TestResult {
        let commit = self
            .write(
                authority,
                QuestCause::CreatureDeath(occurrence),
                TaskBoardAction::CreditKill { race: RAT.into() },
            )
            .await?;
        assert_eq!(
            commit
                .view
                .data
                .bounty
                .active
                .ok_or("active bounty")?
                .current,
            u32::from(sequence)
        );
        Ok(())
    }

    pub(super) async fn assert_credited(&self, repetitions: u16) -> TestResult {
        let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_task_board_receipts WHERE cause_kind='creature_death' AND refusal = 'null'::jsonb")
            .fetch_one(&self.harness.pool).await?;
        assert_eq!(receipts, i64::from(repetitions));
        println!("POSTGRES_CASE_COMPLETED p04_sequential_spawn_and_bounty kills={receipts}");
        Ok(())
    }
}
