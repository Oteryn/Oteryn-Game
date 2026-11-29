use super::fixture::{Harness, debug, run};
use super::npcfix_m38_travel_guards_fixtures::NoPremium;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
use crate::durability::npc_travel::TravelRefusal;
use crate::gameplay_transport::NpcTalkBook;

#[test]
fn free_account_refused_at_premium_boundaries() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("premium-boundaries", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "premium_boundaries", true, false)
                .await?;
            let result = check_quotes(&h).await;
            h.cleanup().await?;
            result
        })
    })
}

async fn check_quotes(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let owner = deps.owner(h, &authority);
    let fence = owner
        .current_quest_fence(deps.admitted.game_session_id)
        .await
        .map_err(|()| "current fence")?
        .ok_or("current fence")?;
    let catalogue = NpcDataCatalogue::load(
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
        std::ffi::OsStr::new("world"),
        npc_catalogue_preproduction_limits(),
    )
    .map_err(debug)?;
    let book = NpcTalkBook::from_model(&catalogue.service_model_for_project().map_err(debug)?);
    let route = |npc: &str, destination: &str| {
        book.get(&format!("oteryn:npc.{npc}"))
            .and_then(|entry| {
                entry
                    .travel_routes
                    .iter()
                    .find(|r| r.route.key == destination)
            })
            .cloned()
            .ok_or_else(|| format!("missing production route {npc}/{destination}"))
    };
    let quote = |route| {
        h.root
            .quote_npc_travel(&authority, &h.node, fence, route, &NoPremium)
    };
    for (npc, destination) in [
        ("captain_bluebear", "edron"),
        ("captain_seagull", "gray_island"),
        ("captain_seahorse", "oramond"),
        ("karith", "port_hope"),
        ("captain_bluebear", "yalahar"),
        ("captain_fearless", "yalahar"),
        ("captain_greyhound", "yalahar"),
        ("captain_sinbeard", "yalahar"),
    ] {
        assert_eq!(
            quote(route(npc, destination)?).await.map_err(debug)?,
            Err(TravelRefusal::PremiumRequired),
            "{npc}/{destination}",
        );
    }

    let free_passages = [
        ("karith", "ab_dendriel"),
        ("karith", "carlin"),
        ("karith", "thais"),
        ("karith", "venore"),
    ];
    for (npc, destination) in free_passages {
        assert_eq!(
            quote(route(npc, destination)?).await.map_err(debug)?,
            Err(TravelRefusal::UnavailableRoute),
            "{npc}/{destination} still requires the quest",
        );
    }

    // Seed the donor's all-routes quest milestone under the same fixture fence.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_character_quest_tracks(character_id, track_key, quest_key, value, committed_character_revision)
         SELECT character_id, 'oteryn:quest-progress/quest/u8_4/in_service_of_yalahar/searoutes_around_yalahar/towns_counter',
         'oteryn:quest.in_service_of_yalahar_quest', 5, character_revision
         FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    for (npc, destination) in free_passages {
        let passage = route(npc, destination)?;
        let fare = passage.route.price;
        assert_eq!(
            quote(passage).await.map_err(debug)?,
            Ok(fare),
            "{npc}/{destination}"
        );
    }
    Ok(())
}
