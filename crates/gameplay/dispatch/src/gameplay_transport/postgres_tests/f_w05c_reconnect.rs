use super::fixture::{Harness, debug};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session, resume_same_session};
use super::{Dependencies, TestResult, classic_quests_fixtures, npc_paid_travel_fixtures};
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::connection::{
    ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority,
};
use crate::gameplay_transport::npc_talk::NpcTalkBook;
use crate::gameplay_transport::npc_voice::NpcVoiceCycle;
use oteryn_gameplay_entities::rashid_schedule::{RASHID_NPC_KEY, destination_at};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::npc_service::NpcConversationState;
use std::time::Duration;

#[test]
fn f_w05c_reconnect_after_rashid_rollover_closes_the_prior_conversation() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "w05c_reconnect", true, false).await?;
        let recovery = RecoverySource::start(&h).await?;
        prepare_owned_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let mut owner = deps.owner(&h, &authority);
        owner.evidence = &recovery.evidence;
        deps.initialize(&owner).await;

        let now = i64::try_from(crate::world_clock::now_utc_ms().ok_or("world clock")?)?;
        let yesterday = destination_at(now - 86_400_000).placement;
        deps.runtime
            .lock()
            .await
            .initialize_pinned_test_position(
                deps.actor,
                MovementLocalPosition {
                    x: i32::from(yesterday.x) + 1,
                    y: i32::from(yesterday.y),
                    floor: -i16::from(yesterday.floor),
                },
            )
            .map_err(debug)?;
        let [rashid] = classic_quests_fixtures::install_positions(
            &owner,
            &deps.admitted,
            [RASHID_NPC_KEY],
            [Position {
                x: yesterday.x,
                y: yesterday.y,
                floor: yesterday.floor,
            }],
        )
        .await?;
        let greeting = npc_paid_travel_fixtures::talk(&owner, &deps, rashid, 1, "hi").await?;
        assert_eq!(
            greeting.conversation.and_then(|dialogue| dialogue.open),
            Some((rashid, NpcConversationState::Open))
        );

        let mut prior = deps.admitted;
        let session = prior.game_session_id;
        prior.first_entry = FirstEntryOutcome::Positioned;
        owner.states.command_ingress.admit(session);
        prior.item_fence = Some(
            owner
                .current_quest_fence(session)
                .await
                .map_err(|()| "quest fence")?
                .ok_or("live controller")?
                .item_fence(),
        );
        assert_eq!(
            owner.lose_control(prior, Duration::ZERO, None).await,
            ControlLossResult::Recorded
        );
        assert!(owner.states.chat.engaged(session).is_some());
        let mut cycle = {
            let runtime = deps.runtime.lock().await;
            NpcVoiceCycle::new(&runtime, &NpcTalkBook::default())
        };
        owner
            .emit_npc_voices(&mut cycle, owner.owner_now().get())
            .await;
        {
            let runtime = deps.runtime.lock().await;
            let visible = runtime.visible_entities();
            let [current] = visible.npcs.as_slice() else {
                return Err("expected exactly one Rashid after rollover".into());
            };
            assert_eq!(runtime.npc_key(current.actor), Some(RASHID_NPC_KEY));
            let today = destination_at(now).placement;
            assert_eq!(
                current.position,
                MovementLocalPosition {
                    x: i32::from(today.x),
                    y: i32::from(today.y),
                    floor: -i16::from(today.floor),
                }
            );
        }
        assert_eq!(owner.states.chat.engaged(session), None);

        let token = RecoverySource::token(7)?;
        let resumed = resume_same_session(
            &owner,
            session,
            &token,
            10,
            prior.continuity.selected_capabilities.as_slice(),
        )
        .await?;
        assert_eq!(resumed.game_session_id, session);
        assert_eq!(
            resumed.continuity.connection_generation,
            prior.continuity.connection_generation + 1
        );
        assert_eq!(
            resumed
                .item_fence
                .ok_or("resumed item fence")?
                .connection_generation
                .get(),
            resumed.continuity.connection_generation
        );
        let actor = resumed.runtime_actor.ok_or("resumed actor")?;
        assert_eq!(Some(actor), prior.runtime_actor);
        let update = owner
            .npc_follow(actor, session, Some(rashid))
            .await
            .ok_or("closing delta")?;
        assert_eq!(update.conversation.ok_or("closed conversation")?.open, None);
        assert!(update.window.is_none());
        assert!(owner.npc_follow(actor, session, None).await.is_none());

        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED f_w05c_reconnect_after_rashid_rollover_closes_the_prior_conversation"
        );
        Ok(())
    })
}
