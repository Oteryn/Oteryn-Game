use super::fixture::{Harness, debug};
use super::soul_war_fixtures::current;
use super::srx3_activity_source_fixture::SourceScene;
use super::{ComposedFreshAdmission, TestResult, reset};
use crate::content::bosses::activity_template::PinnedActivitySourceRoom;
use crate::durability::character_progression::CharacterProgressionError;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::AdmittedSession;
use oteryn_gameplay_encounters::bosses::endgame_entry::EntryRefusal;
use oteryn_gameplay_quests::quest::{rotten_blood, soul_war};
use oteryn_protocol_oteryn::{CommandStatus, boss_encounter as wire};

#[test]
fn f_w11_levers_reject_invalid_entry_without_changing_character_or_handoff() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        for (boss, minimum, soul) in [
            (
                "oteryn:creature.goshnar_s_spite",
                soul_war::MINIMUM_LEVEL,
                true,
            ),
            (
                "oteryn:creature.murcion",
                rotten_blood::REQUIRED_LEVEL,
                false,
            ),
        ] {
            check_lever(&admin, boss, minimum - 1, soul, false).await?;
            check_lever(&admin, boss, minimum, soul, true).await?;
        }
        eprintln!(
            "POSTGRES_CASE_COMPLETED f_w11_levers_reject_invalid_entry_without_changing_character_or_handoff"
        );
        Ok(())
    })
}

async fn check_lever(
    admin: &str,
    boss: &str,
    level: u32,
    soul: bool,
    eligible_level: bool,
) -> TestResult {
    reset();
    let candidate = crate::content::bosses::activity_template::captured_boss_levers()
        .map_err(debug)?
        .into_iter()
        .find(|row| row.creature_key.as_deref() == Some(boss))
        .ok_or("captured lever")?;
    let &[x, y, z] = candidate.lever_positions.first().ok_or("entry pad")?;
    let source = if soul {
        PinnedActivitySourceRoom::GoshnarsSpite
    } else {
        PinnedActivitySourceRoom::Murcion
    };
    let scene = SourceScene::new(
        source,
        crate::foundation::MovementLocalPosition {
            x,
            y,
            floor: i16::try_from(z)?,
        },
    )?;
    let deps = scene.dependencies()?;
    let h = Harness::create_with_admission_seed(admin.to_owned(), "f_w11_refusals", false, false)
        .await?;
    let evidence = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
    super::house_transfer_fixtures::prepare_owned_session(&h).await?;
    let funds = [("oteryn:item.tibia.i3043", 100); 5];
    if !soul && eligible_level {
        super::item_look_fixtures::seed_main_backpack(&h, &funds).await?;
    }
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut owner = deps.owner(&h, &authority);
    owner.evidence = &evidence.evidence;
    owner.active_generation = scene.controller.active();
    // Leave the source room unqualified. The generic lever route checks the
    // prerequisites, then has no durable boss room to enter.
    owner.rooms = crate::gameplay_transport::SeamRooms::new(None, None);
    super::boss_activity_fixtures::issue_content_and_reset(&h, &scene.pin).await?;
    let mut admitted = deps.admitted;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[
            4,
            6,
            7,
            10,
            11,
            15,
            18,
            23,
            92,
            wire::CAPABILITY_BOSS_ENCOUNTER_V1,
        ],
    )
    .ok_or("native boss capabilities")?;
    super::srx3_activity_source_fixture::prepare_player(&h, &owner, &mut admitted, level).await?;
    let key = wire::encode_boss_key(boss).map_err(debug)?;
    let fence = current(&owner, admitted.game_session_id).await?;
    admitted.item_fence = Some(fence.item_fence());
    if eligible_level {
        assert_refusal(&owner, admitted, 1, &[10, 3, b'b'], None).await?;
        assert_refusal(
            &owner,
            admitted,
            2,
            &key,
            Some(wire::BossActivityRefusal::AuthorityRejected),
        )
        .await?;
        assert_eq!(
            owner.endgame_boss_entry(admitted, &key).await?,
            Err(EntryRefusal::QuestAccess),
            "{boss} requires quest access"
        );
        let mut stale = admitted;
        stale.continuity.connection_generation += 1;
        assert_refusal(&owner, stale, 3, &key, None).await?;
        assert!(
            matches!(
                owner.endgame_boss_entry(stale, &key).await,
                Err(CharacterProgressionError::AuthorityRejected)
            ),
            "{boss} accepted a stale generation"
        );
    } else {
        assert_refusal(
            &owner,
            admitted,
            1,
            &key,
            Some(wire::BossActivityRefusal::Level),
        )
        .await?;
        busy_lever(&owner, admitted, 2, &key, wire::BossActivityRefusal::Level).await?;
    }
    assert_eq!(current(&owner, admitted.game_session_id).await?, fence);
    assert_no_handoff(&h).await?;

    if eligible_level {
        if soul {
            let grant = super::soul_war_fixtures::command(
                &owner,
                admitted.game_session_id,
                10,
                crate::durability::quest_state::soul_war::SoulWarCommand::Start,
            )
            .await?;
            assert_eq!(grant.result, Ok(()));
        } else {
            let catalogue =
                oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                    .map_err(debug)?;
            owner.quest_catalogue = Some(std::sync::Arc::new(catalogue.catalogue().clone()));
            owner.admit_quest_session(&admitted).await;
            sqlx::query("INSERT INTO game_type2_audit_activation VALUES(1,now()) ON CONFLICT (id) DO NOTHING")
                .execute(&h.pool)
                .await?;
            let player = admitted.runtime_actor.ok_or("player for access dialogue")?;
            let session = admitted.game_session_id;
            let npc = super::rotten_blood_progression_fixtures::place_npc(
                &owner,
                player,
                session,
                "oteryn:npc.bloodshade_sacrifice",
            )
            .await?;
            for (id, text) in (40..).zip(["hi", "quest", "detour", "yes", "yes"]) {
                owner.clock_origin = owner
                    .clock_origin
                    .checked_sub(std::time::Duration::from_secs(2))
                    .ok_or("action pace")?;
                super::rotten_blood_progression_fixtures::talk(
                    &owner, player, session, npc, id, text,
                )
                .await?;
            }
        }
        let fence = current(&owner, admitted.game_session_id).await?;
        admitted.item_fence = Some(fence.item_fence());
        assert_eq!(owner.endgame_boss_entry(admitted, &key).await?, Ok(()));
        let final_boss = if soul {
            "oteryn:creature.goshnar_s_megalomania_purple"
        } else {
            "oteryn:creature.bakragore"
        };
        let final_key = wire::encode_boss_key(final_boss).map_err(debug)?;
        assert_eq!(
            owner.endgame_boss_entry(admitted, &final_key).await?,
            Err(EntryRefusal::BossChain),
        );
        assert_refusal(
            &owner,
            admitted,
            49,
            &final_key,
            Some(wire::BossActivityRefusal::AuthorityRejected),
        )
        .await?;
        assert_refusal(
            &owner,
            admitted,
            50,
            &key,
            Some(wire::BossActivityRefusal::ContentUnavailable),
        )
        .await?;
        // A qualified origin still cannot enter until its destination room is registered.
        owner.rooms =
            crate::gameplay_transport::SeamRooms::new(Some(&scene.room), Some(&scene.room));
        assert_refusal(
            &owner,
            admitted,
            51,
            &key,
            Some(wire::BossActivityRefusal::ContentUnavailable),
        )
        .await?;
        assert_eq!(current(&owner, admitted.game_session_id).await?, fence);
        assert_no_handoff(&h).await?;
        if !soul {
            let fees: Vec<i64> = sqlx::query_scalar(
                "SELECT fee_gold_units FROM game_item_fee_burns WHERE cause_kind=15",
            )
            .fetch_all(&h.pool)
            .await?;
            assert_eq!(fees, [i64::try_from(rotten_blood::ACCESS_PRICE)?]);
        }
    }
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
}

async fn assert_refusal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    id: u64,
    request: &[u8],
    expected: Option<wire::BossActivityRefusal>,
) -> TestResult {
    let (status, payload) = owner
        .boss_activity_wire(admitted, id, wire::COMMAND_TYPE_BOSS_LEVER, request)
        .await
        .ok_or("lever refusal reply")?;
    assert_eq!(status, CommandStatus::Rejected, "command {id}");
    if let Some(reason) = expected {
        assert_eq!(
            wire::decode_boss_activity_reply(&payload),
            Ok(wire::BossActivityReply::Refused(reason)),
            "command {id}"
        );
    } else {
        assert!(payload.is_empty(), "command {id}: {payload:?}");
    }
    Ok(())
}

/// A lever whose first read finds the durability holder busy waits for it and answers with
/// the same reason as with a free holder.
async fn busy_lever(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    id: u64,
    request: &[u8],
    expected: wire::BossActivityRefusal,
) -> TestResult {
    use crate::gameplay_transport::{COMMAND_HOLDER_WINDOW, HOLDER_TICKET_REGISTERED};

    let holder = tokio::time::timeout(
        COMMAND_HOLDER_WINDOW,
        owner.root.issue_ready_semantic_pass(),
    )
    .await??;
    let registered = std::sync::Arc::new(tokio::sync::Notify::new());
    let lever =
        crate::durability::DurabilityRoot::with_holder_owner(HOLDER_TICKET_REGISTERED.scope(
            std::sync::Arc::clone(&registered),
            assert_refusal(owner, admitted, id, request, Some(expected)),
        ));
    tokio::pin!(lever);
    tokio::select! {
        biased;
        result = &mut lever => {
            result?;
            return Err("the lever ended before queueing behind the busy holder".into());
        }
        () = registered.notified() => {}
    }
    holder.run(|_, _| Box::pin(async { Ok(()) })).await?;
    tokio::time::timeout(COMMAND_HOLDER_WINDOW, lever).await?
}

async fn assert_no_handoff(h: &Harness) -> TestResult {
    let handoff: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM game_activity_handoff_groups)")
            .fetch_one(&h.pool)
            .await?;
    assert!(!handoff);
    Ok(())
}
