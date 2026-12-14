//! Real NPC dispatch and durable quest receipts for the two starting NPCs.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::WorldId;
use std::sync::Arc;

const MISSION: &str = "oteryn:quest-progress/podzilla/mission";
const RANK: &str = "oteryn:quest-progress/rathleton/rank";
const SPENT: &str = "oteryn:quest-progress/rathleton/votes-spent";
const VOTES: &str = "oteryn:quest-progress/quest/u10_50/oramond_quest/voting_points";

#[test]
fn podzilla_gunther_accepts_after_the_offer() -> TestResult {
    scenario("podzilla", "oteryn:npc.gunther", false)
}

#[test]
fn rathleton_shortcut_ballot_debits_and_earns_commoner() -> TestResult {
    scenario("rathleton", "oteryn:npc.marvin", true)
}

fn scenario(name: &'static str, key: &'static str, voting: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        run(async move |admin| {
            let h = Harness::create_with_admission_seed(admin, name, true, false).await?;
            let result: TestResult = async {
                prepare_current_session(&h).await?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
                let world = WorldId::decode(&id(42)).map_err(debug)?;
                let (controller, pin) = super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
                let deps = Dependencies::with_content_and_capacity(
                    pin.into_channel_pin(),
                    crate::content::qualify_native_entry_room(world).map_err(debug)?,
                    crate::spell::cast::v1_spell_book().map_err(debug)?,
                    3,
                )?;
                deps.runtime.lock().await.initialize_first_entry_position(deps.actor).map_err(debug)?;
                let mut owner = deps.owner(&h, &authority);
                owner.active_generation = Some(controller.active().ok_or("active content generation")?);
                let loaded = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1").map_err(debug)?;
                let catalogue = loaded.catalogue();
                owner.quest_catalogue = Some(Arc::new(catalogue.clone()));
                let (consumer, clock, activation, _) =
                    crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::current(id(40));
                h.root.latch_premium_activation(
                    &activation.activation_id,
                    activation.switch_over_us,
                    activation.switch_over_us + 60_000_000,
                ).await.map_err(debug)?;
                let premium = crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
                    consumer, Some(clock), Some(activation), Some(h.root.clone()),
                );
                owner.premium_coordinator = Some(&premium);
                let mut admitted = deps.admitted;
                owner.admit_progression_session(&mut admitted).await;
                deps.initialize(&owner).await;
                owner.admit_premium(id(40), admitted.game_session_id);
                owner.refresh_quest_session(admitted.game_session_id, true).await;
                let [npc] = super::classic_quests_fixtures::install(&owner, &admitted, [key]).await?;
                let talk = super::classic_quests_fixtures::talk;
                talk(&mut owner, &admitted, npc, 1, "hi").await?;
                if voting {
                    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
                        &h, &owner, &admitted, &[(VOTES.into(), 1)], 106,
                    ).await?;
                    owner.refresh_quest_session(admitted.game_session_id, false).await;
                    let ballot = ["voting", "topic", "shortcut", "catacombs", "1", "yes"];
                    for (offset, word) in ballot.into_iter().enumerate() {
                        talk(&mut owner, &admitted, npc, 2 + u64::try_from(offset)?, word).await?;
                    }
                    assert_eq!(track(&h, VOTES).await?, Some(0));
                    assert_eq!(track(&h, SPENT).await?, Some(1));

                    let mut reply = Vec::new();
                    for (offset, word) in ballot.into_iter().enumerate() {
                        reply = talk(&mut owner, &admitted, npc, 8 + u64::try_from(offset)?, word).await?;
                    }
                    assert_eq!(reply, ["You have no votes to spend."]);
                    assert_eq!(track(&h, VOTES).await?, Some(0));
                    assert_eq!(track(&h, SPENT).await?, Some(1));
                    talk(&mut owner, &admitted, npc, 14, "promotion").await?;
                    assert_eq!(track(&h, RANK).await?.unwrap_or(0), 0);

                    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
                        &h, &owner, &admitted, &[(VOTES.into(), 1), (SPENT.into(), 49)], 107,
                    ).await?;
                    owner.refresh_quest_session(admitted.game_session_id, false).await;
                    for (offset, word) in ballot.into_iter().enumerate() {
                        talk(&mut owner, &admitted, npc, 15 + u64::try_from(offset)?, word).await?;
                    }
                    talk(&mut owner, &admitted, npc, 21, "promotion").await?;
                    assert_eq!(track(&h, RANK).await?, Some(1));
                    let awarded: i64 = sqlx::query_scalar(
                        "SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1",
                    ).bind("oteryn:achievement/rathleton_commoner").fetch_one(&h.pool).await?;
                    assert_eq!(awarded, 1);
                } else {
                    talk(&mut owner, &admitted, npc, 2, "yes").await?;
                    assert_eq!(track(&h, MISSION).await?, None);
                    let offer = talk(&mut owner, &admitted, npc, 3, "mission").await?;
                    assert!(offer.iter().any(|line| line.contains("plant")));
                    talk(&mut owner, &admitted, npc, 4, "yes").await?;
                    assert_eq!(track(&h, MISSION).await?, Some(1));
                }
                Ok(())
            }.await;
            h.cleanup().await?;
            result
        })
    })
}

async fn track(h: &Harness, key: &str) -> TestResult<Option<i64>> {
    Ok(
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(key)
            .fetch_optional(&h.pool)
            .await?,
    )
}
