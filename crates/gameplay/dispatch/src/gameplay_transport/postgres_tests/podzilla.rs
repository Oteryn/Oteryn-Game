//! Sealed boss progress gates the production Two Lips reward.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::WorldId;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_quests::quest::{loader::load_embedded_quest_state, podzilla, reward_callbacks};
use std::sync::Arc;

#[test]
fn podzilla_two_lips_refuses_the_base_outfit_before_rootkraken_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_report(false)
}

#[test]
fn podzilla_two_lips_grants_only_the_base_outfit_once_after_rootkraken_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_report(true)
}

fn run_report(victory: bool) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("podzilla-report", move || {
        run(async |admin| {
            let harness = Harness::create_with_admission_seed(admin, "podzilla_report", true, false).await?;
            let result = report(&harness, victory).await;
            harness.cleanup().await?;
            result
        })
    })
}

async fn report(h: &Harness, victory: bool) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    let deps = Dependencies::with_content_and_capacity(
        pin.into_channel_pin(),
        crate::content::qualify_native_entry_room(world).map_err(debug)?,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        7,
    )?;
    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root.latch_premium_activation(
        &activation.activation_id, activation.switch_over_us, activation.switch_over_us + 60_000_000,
    ).await?;
    let premium = SpellPremiumCoordinator::new(
        consumer, Some(clock), Some(activation), Some(h.root.clone()),
    );
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(controller.active().ok_or("active generation")?);
    owner.premium_coordinator = Some(&premium);
    let catalogue = load_embedded_quest_state("content-1").map_err(debug)?.catalogue().clone();
    let claim = reward_callbacks::offered_for(&catalogue)?
        .into_iter()
        .find(|row| row.key == "oteryn:quest-reward/podzilla/leader")
        .ok_or("production Podzilla claim")?;
    let minimum_level = catalogue.authored_bindings()
        .and_then(|bindings| bindings.quests.iter().find(|quest| quest.quest == podzilla::QUEST))
        .and_then(|quest| quest.admission.as_ref()).ok_or("Podzilla admission")?.minimum_level;
    owner.quest_catalogue = Some(Arc::new(catalogue));
    let mut admitted = deps.admitted;
    admitted.first_entry = crate::gameplay_transport::connection::FirstEntryOutcome::Positioned;
    admitted.runtime_actor = Some(deps.actor);
    let fence = owner.current_quest_fence(admitted.game_session_id).await
        .map_err(|()| "initial quest fence")?.ok_or("initial quest fence")?;
    admitted.item_fence = Some(fence.item_fence());
    {
        let mut runtime = deps.runtime.lock().await;
        runtime.initialize_first_entry_position(deps.actor).map_err(debug)?;
        runtime.bind_attacker_lease(
            deps.actor, admitted.game_session_id,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
                fence.character_lease_generation,
            ).map_err(debug)?,
        ).map_err(debug)?;
    }
    owner.admit_premium(id(40), admitted.game_session_id);
    // The reward mints an item: it needs a main backpack and durably active content.
    super::item_look_fixtures::seed_main_backpack(h, &[]).await?;
    let content_pin = owner.runtime.lock().await.content_pin().clone();
    super::e2e_mkt_rows::record_activation(h, &content_pin).await?;
    super::qengine_outfit_stories_fixtures::seed_production_progression_context(
        h,
        &owner,
        admitted.game_session_id,
    )
    .await?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    super::qengine_outfit_stories_fixtures::earn_level(&owner, &admitted, &authority, minimum_level).await?;
    let cleared = claim.storage[0].minimum;
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h, &owner, &admitted, &[(podzilla::TRACK.into(), cleared - i64::from(!victory))], 59,
    ).await?;
    owner.refresh_quest_session(admitted.game_session_id, true).await;
    let [npc] = super::classic_quests_fixtures::install(&owner, &admitted, [claim.npc.as_str()]).await?;
    super::qd_world_fixtures::select_talk_capabilities(&owner, &mut admitted, &[3, 6, 25])?;
    for (command, word) in [(601, "hi"), (602, "leader"), (603, "leader")] {
        super::qengine_rewards_fixtures::talk(&mut owner, &mut admitted, npc, command, word).await?;
    }
    let grants: Vec<String> = sqlx::query_scalar(
        "SELECT unlock_key FROM game_account_appearance_unlocks WHERE unlock_key LIKE 'oteryn:outfit.rootwalker/quest-grant/%' ORDER BY unlock_key",
    ).fetch_all(&h.pool).await?;
    let completions: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$1 AND completes",
    ).bind(podzilla::QUEST).fetch_one(&h.pool).await?;
    if victory {
        assert_eq!(grants, ["oteryn:outfit.rootwalker/quest-grant/0"]);
        assert_eq!(completions, 1);
    } else {
        assert!(grants.is_empty());
        assert_eq!(completions, 0);
    }
    Ok(())
}
