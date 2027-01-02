//! Buy the daily entitlement, sail to Travora and return through the remembered port.
use super::classic_quests_fixtures::{install_published, talk, talk_expecting};
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::npc_catalogue::travel::TravelRoute;
use crate::foundation::{ChannelContentPin, WorldId};
use crate::gameplay_transport::npc_talk::NpcTalkBook;
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use std::{sync::Arc, time::Instant};

const NAME: &str = "travora_ticket_journey";

#[test]
fn travora_ticket_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            run(async |admin| {
                let h = Harness::create_with_admission_seed(admin, NAME, true, false).await?;
                let result = journey(&h).await;
                h.cleanup().await?;
                result
            })
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn state(h: &Harness, track: &str) -> TestResult<(Option<i64>, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT value FROM game_character_quest_tracks WHERE track_key=$1),
        (SELECT balance FROM game_account_bank_balances)",
    )
    .bind(track)
    .fetch_one(&h.pool)
    .await?)
}

async fn journey(h: &Harness) -> TestResult {
    let catalogue = crate::content::NpcDataCatalogue::load(
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
        std::ffi::OsStr::new("world"),
        crate::content::npc_catalogue_preproduction_limits(),
    )
    .map_err(debug)?;
    let book = NpcTalkBook::from_model(&catalogue.service_model_for_project().map_err(debug)?);
    let route = |npc: &str, keyword: &str| -> TestResult<TravelRoute> {
        book.get(npc)
            .and_then(|entry| {
                entry
                    .travel_routes
                    .iter()
                    .find(|route| route.keyword == keyword)
            })
            .cloned()
            .ok_or_else(|| format!("missing published route {npc}/{keyword}").into())
    };
    let quest_state = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    let purchase = quest_state
        .catalogue()
        .transition("oteryn:quest-reward/travora/petros")
        .ok_or("published Petros ticket purchase")?;
    let callbacks =
        oteryn_gameplay_quests::quest::reward_callbacks::offered_for(quest_state.catalogue())
            .map_err(debug)?;
    let sale = callbacks
        .iter()
        .find(|callback| callback.key == purchase.key)
        .ok_or("published Petros offer")?;

    let captain = "oteryn:npc.captain_tiberius";
    let inbound = route(&sale.npc, "travora")?;
    let home = route(captain, "darashia")?;
    let port = &home.route.destination;
    let deck = &inbound.route.destination;
    let ticket = inbound.ticket.as_ref().ok_or("ticket requirement")?;
    let track = &ticket.track;
    let fee = i64::try_from(sale.fee.as_ref().ok_or("ticket fee")?.gold)?;
    assert_eq!((fee, ticket.valid_for_seconds), (1000, 86400));
    assert_eq!(purchase.effects.len(), 1);
    assert_eq!(&purchase.effects[0].track, track);
    assert!(!purchase.completes);
    assert!(!inbound.route.premium && inbound.route.min_level.is_none());
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, activated) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
    let room = activated.qualified_room();
    let bundle = super::qc_pinned_world::world_near(
        controller
            .active()
            .and_then(|active| active.native_gameplay())
            .ok_or("native content")?,
        &[
            (port.x.try_into()?, port.y.try_into()?),
            (deck.x.try_into()?, deck.y.try_into()?),
        ],
    )?;
    let cells = bundle
        .movement_cells(room.movement_cells())
        .map_err(debug)?;
    let channel_pin = ChannelContentPin::from_activation(
        world,
        activated.activation_sequence(),
        activated.identity().server_artifact_digest(),
        activated.identity().client_artifact_digest(),
        bundle.frame_binding_digest(world),
        bundle.map_revision_digest(),
        (port.x, port.y, port.floor),
    );
    let deps = Dependencies::with_content_and_capacity(
        channel_pin,
        room.clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        5,
    )?;
    deps.runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = controller.active();
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(quest_state.catalogue().clone()));
    let session = deps.admitted.game_session_id;
    sqlx::query(
        "INSERT INTO game_type2_audit_activation VALUES(1,now()) ON CONFLICT (id) DO NOTHING",
    )
    .execute(&h.pool)
    .await?;

    // Fund two tickets so a replay cannot fail merely for lack of gold.
    super::guild_bank_fixtures::bank_seed::balance(h, id(40), id(41), fee * 2, 80).await?;
    owner.refresh_quest_session(session, true).await;
    let placements = {
        let (bytes, _) = super::qc_pinned_world::artifact()?;
        oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?.npcs
    };
    let a = &deps.admitted;
    let [petros, tiberius] =
        install_published(&owner, a, [&sale.npc, captain], &placements).await?;
    talk(&mut owner, a, petros, 1, "hi").await?;
    talk(&mut owner, a, petros, 2, "ticket").await?;
    talk(&mut owner, a, petros, 3, "no").await?;
    talk(&mut owner, a, petros, 4, "yes").await?;
    assert_eq!(
        state(h, track).await?,
        (None, fee * 2),
        "confirmation after cancellation"
    );
    let offer = talk(&mut owner, a, petros, 5, "ticket").await?;
    assert!(
        offer
            .iter()
            .any(|line| line.contains(&format!("{fee} gold"))),
        "{offer:?}"
    );
    assert_eq!(
        owner
            .states
            .npc_conversations
            .fixture_quest_topic(session)?,
        sale.topic
    );
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&h.pool)
            .await?;

    let bought = talk(&mut owner, a, petros, 6, "yes").await?;
    assert!(
        bought
            .iter()
            .any(|line| line.contains("valid for 24 hours")),
        "{bought:?}"
    );
    let (stamp, balance) = state(h, track).await?;
    let stamp = stamp.ok_or("missing purchase timestamp")?;
    assert!(stamp >= now);
    assert_eq!(balance, fee);
    talk(&mut owner, a, petros, 7, "ticket").await?;
    let refused = talk_expecting(
        &mut owner,
        a,
        petros,
        8,
        "yes",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    assert!(
        refused.iter().any(|line| sale.failure_reply.contains(line)),
        "{refused:?}"
    );
    assert_eq!(state(h, track).await?, (Some(stamp), fee));
    for (npc, keyword, command, destination) in [
        (petros, inbound.keyword.as_str(), 9, deck),
        (tiberius, "passage", 12, port),
    ] {
        if npc == tiberius {
            // Let the server's three-second travel lock expire on its database clock.
            sqlx::query(
                "SELECT pg_sleep(GREATEST(0, extract(epoch FROM
                   arrived_at + interval '3 seconds' - clock_timestamp())))
                 FROM game_newhaven_travel_receipts WHERE command_id = 10",
            )
            .execute(&h.pool)
            .await?;
            talk(&mut owner, a, npc, 11, "hi").await?;
        }
        let quote = talk(&mut owner, a, npc, command, keyword).await?;
        let expected = if npc == petros {
            "for 0 gold"
        } else {
            &home.keyword
        };
        assert!(
            quote
                .iter()
                .any(|line| line.to_lowercase().contains(expected)),
            "{quote:?}"
        );
        talk(&mut owner, a, npc, command + 1, "yes").await?;
        let position = deps
            .runtime
            .lock()
            .await
            .read_actor_position(deps.actor)
            .map_err(debug)?
            .position();
        assert_eq!(
            (position.x, position.y, position.floor),
            (destination.x, destination.y, destination.floor)
        );
        let fare: i64 = sqlx::query_scalar(
            "SELECT fare_gold_units FROM game_newhaven_travel_receipts
             WHERE command_id = $1::bigint AND arrived_at IS NOT NULL",
        )
        .bind(i64::try_from(command + 1)?)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(fare, 0);
        assert_eq!(state(h, track).await?, (Some(stamp), fee));
    }
    Ok(())
}
