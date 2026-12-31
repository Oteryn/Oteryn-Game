//! Count the introductory hunt through the native death queue without seeding shop points.
use super::{
    Dependencies, TestResult,
    fixture::{Harness, debug, fence, id, run},
    initialize_positioned_actor_with_lease, prepare_current_session,
};
use crate::gameplay_transport::{
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    connection::FirstEntryOutcome,
    task_board::TaskBoardReply,
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{
    authored_bindings::{Bindings, Trigger},
    loader, task_board,
};
use oteryn_protocol_oteryn::task_board as wire;
use std::time::Instant;

#[test]
fn falconer_weekly_entry_and_shop_refusals() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::scenario_thread::run_with_stack("falconer-weekly", 256 << 20, scenario);
    eprintln!(
        "POSTGRES_CASE_COMPLETED falconer-weekly duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn scenario() -> TestResult {
    run(async |admin| {
        let bindings = Bindings::parse(include_bytes!(
            "../../../../../../content/quests/authored-bindings/qmech-m01c-falconer.json"
        ))?;
        let [quest] = bindings.quests.as_slice() else {
            return Err("expected Falconer quest".into());
        };
        let Trigger::Kill { counter } = &quest.stages[1].trigger else {
            return Err("expected introductory Falconer hunt".into());
        };
        assert_eq!(counter.creature, "oteryn:creature.dragon");
        let track = quest
            .tracks
            .iter()
            .find(|row| row.key == counter.gate)
            .ok_or("Falconer route")?;
        let admission = quest.admission.as_ref().ok_or("Falconer admission")?;
        assert!(!admission.premium && admission.prerequisites.is_empty());

        let h = Harness::create_with_admission_seed(admin, "falconer_weekly", false, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = fence(1)?.runtime_scope.world_id();
        let (controller, pin) = crate::content::native_gameplay::test_support::cosmetics_fixture::activated_with_optional_cosmetics(
            world, Some(include_bytes!("../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json")), None,
        );
        let room = pin.qualified_room().clone();
        let pin = pin.into_channel_pin();
        super::e2e_mkt_rows::record_activation(&h, &pin).await?;
        super::e2e_mkt_rows::initialize_reset(&h, &room).await?;
        let deps = Dependencies::with_content(
            pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = controller.active();
        owner
            .active_generation
            .and_then(|generation| generation.native_gameplay())
            .ok_or("native gameplay")?
            .install_companion_policies(&mut *owner.runtime.lock().await)
            .map_err(debug)?;
        let lowered = loader::load_embedded_quest_state("content-1").map_err(debug)?;
        let catalogue = task_board::extend(lowered.catalogue()).map_err(debug)?;
        assert!(catalogue.definition_hash(&quest.quest).is_some());
        owner.quest_catalogue = Some(std::sync::Arc::new(catalogue));
        initialize_positioned_actor_with_lease(&owner, &deps).await?;
        let mut admitted = deps.admitted;
        let session = admitted.game_session_id;
        owner.admit_progression_session(&mut admitted).await;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(
            owner
                .current_quest_fence(session)
                .await
                .map_err(|()| "quest fence")?
                .ok_or("session")?
                .item_fence(),
        );
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[1, wire::CAPABILITY_TASK_BOARD_V1],
        )
        .ok_or("Task Board capability")?;
        // Prepare only the authored minimum level through the native XP owner.
        super::questpc6_fibula_route_fixtures::level(
            &owner,
            &mut admitted,
            admission.minimum_level,
        )
        .await?;
        owner.refresh_quest_session(session, true).await;
        let character = id(41);
        let progress = || {
            sqlx::query_scalar::<_, i64>(
                "SELECT value FROM game_character_quest_tracks
                 WHERE character_id=encode($1,'hex')::uuid AND track_key=$2",
            )
            .bind(character.as_slice())
            .bind(&track.key)
            .fetch_optional(&h.pool)
        };
        let board = async |ordinal, action, selection| -> TestResult<wire::full::Reply> {
            let payload = wire::full::encode_request(&wire::full::Request {
                action,
                selection,
                race: String::new(),
            })
            .map_err(debug)?;
            let reply = owner
                .task_board_wire(admitted, ordinal, wire::COMMAND_TYPE_TASK_BOARD, &payload)
                .await;
            let TaskBoardReply::Payload(bytes) = reply else {
                return Err(format!("board action {action}: {reply:?}").into());
            };
            wire::full::decode_reply(&bytes).map_err(debug)
        };
        assert_eq!(progress().await?.unwrap_or(track.initial), 0);
        let start = board(1, 5, 0).await?;
        assert_eq!((start.refusal, start.points), (0, 0));
        assert!(start.weekly.started);
        assert_eq!(progress().await?, Some(1));
        assert_eq!(board(2, 5, 0).await?.refusal, 2, "already active");
        let mut offers = task_board::full::SHOP_OFFERS
            .iter()
            .filter(|row| row.name.starts_with("Falconer ("));
        for (addon, refusal) in [(0, 4), (1, 8), (2, 8)] {
            let offer = offers.next().ok_or("Falconer shop offer")?;
            assert_eq!(offer.addon, addon);
            let row = start
                .shop
                .iter()
                .find(|row| row.index == offer.id)
                .ok_or("live offer")?;
            assert_eq!(
                (row.primary, row.addon, row.price),
                (u32::from(offer.appearance_or_item), addon, offer.points)
            );
            let denied = board(3 + u64::from(addon), 16, offer.id).await?;
            assert_eq!((denied.refusal, denied.points), (refusal, 0));
            assert_eq!(denied.shop, start.shop);
        }
        assert_eq!(progress().await?, Some(1));
        for kill in 1..=counter.maximum {
            super::creature_death_fixtures::death(
                &owner,
                &admitted,
                &counter.creature,
                5 + u64::try_from(kill)?,
            )
            .await?;
            let credit: i64 = sqlx::query_scalar(
                "SELECT value FROM game_character_quest_tracks
                 WHERE character_id=encode($1,'hex')::uuid AND track_key=$2",
            )
            .bind(character.as_slice())
            .bind(&counter.track)
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(credit, kill);
            if kill % 32 == 0 {
                super::creature_death_fixtures::clear_hunting_ground(&h.pool).await?;
            }
            assert_eq!(
                progress().await?,
                Some(if kill == counter.maximum { 2 } else { 1 })
            );
        }
        let grants: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_account_achievement_grant_requests WHERE achievement_key=$1",
        )
        .bind("oteryn:achievement/falconer")
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(grants, 0);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
