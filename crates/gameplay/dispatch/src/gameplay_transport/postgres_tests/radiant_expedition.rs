//! The original expedition uses canonical NPC services and existing paid-travel guards.
use super::fixture::{Harness, debug, id, run};
use super::npc_paid_travel_fixtures::{dispatch_talk, line, talk};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::content::native_gameplay::test_support::activated_with_loot_tables;
use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
use crate::foundation::{
    ChannelContentPin, MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements,
};
use crate::gameplay_transport::npc_talk::NpcTalkBook;
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::npc_service::{NpcConversationState, NpcIntentDisposition};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

const ARDEN: &str = "oteryn:npc.arden_cole";
const MIRA: &str = "oteryn:npc.mira_sedge";
const QUAY: TilePos = TilePos {
    x: 32312,
    y: 32210,
    floor: -6,
};
const RADIANT: TilePos = TilePos {
    x: 33991,
    y: 32638,
    floor: -4,
};
const TRACK: &str = "oteryn:quest-progress/radiant-expedition/briefing";
const SHIPS: &str = "oteryn:achievement/ship_s_kobold";

#[test]
fn radiant_expedition_talk_round_trip_gates_departure_without_achievement_credit() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("radiant-expedition-travel", || {
        run(async |admin| {
            reset();
            let h = Harness::create_with_admission_seed(admin, "radiant_expedition", false, false)
                .await?;
            let result = Box::pin(journey(&h)).await;
            h.cleanup().await?;
            result
        })
    })
}

fn actor_placements(content: &Path) -> TestResult<NpcPlacementTable> {
    let index: serde_json::Value = serde_json::from_slice(&std::fs::read(
        content.join("world/npc-placements/index.json"),
    )?)?;
    let root = content.parent().ok_or("content root")?;
    let mut npcs = Vec::new();
    for path in index["shards"].as_array().ok_or("NPC placement shards")? {
        let shard: serde_json::Value = serde_json::from_slice(&std::fs::read(
            root.join(path.as_str().ok_or("NPC placement path")?),
        )?)?;
        for row in shard["records"].as_array().ok_or("NPC placements")? {
            let placement = &row["declaration"];
            let key = placement["npc"].as_str().ok_or("NPC placement identity")?;
            if !matches!(key, ARDEN | MIRA) {
                continue;
            }
            let cell = &placement["cell"];
            assert_eq!(placement["direction"], "north");
            let landing = if key == MIRA { RADIANT } else { QUAY };
            assert_eq!(cell["x"], landing.x);
            assert_eq!(cell["y"], landing.y + 1);
            assert_eq!(cell["floor"], -landing.floor);
            npcs.push(NpcPlacements {
                key: key.to_owned(),
                placements: vec![NpcPlacement {
                    x: u16::try_from(cell["x"].as_u64().ok_or("NPC x")?)?,
                    y: u16::try_from(cell["y"].as_u64().ok_or("NPC y")?)?,
                    floor: -i8::try_from(cell["floor"].as_u64().ok_or("NPC floor")?)?,
                    direction: MovementFacing::North,
                }],
            });
        }
    }
    npcs.sort_by(|a, b| a.key.cmp(&b.key));
    assert_eq!(
        npcs.iter().map(|npc| npc.key.as_str()).collect::<Vec<_>>(),
        [ARDEN, MIRA]
    );
    Ok(NpcPlacementTable { npcs })
}

async fn journey(h: &Harness) -> TestResult {
    sqlx::query("INSERT INTO game_character_progression_state VALUES (encode($1,'hex')::uuid,1,299,999,'profile-1','ruleset-1','content-1','simulation-1','evidence-1','declaration-1','policy-1','reward-1')")
        .bind(id(41).as_slice()).execute(&h.pool).await?;
    super::achievement_granters::seed_progress(h, SHIPS, 1249).await?;
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, activated) = activated_with_loot_tables(world, None);
    let active = controller.active().ok_or("active content")?;
    let native = active.native_gameplay().ok_or("native catalogue")?;
    let room = activated.qualified_room();
    let content = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content"));
    let table = actor_placements(content)?;
    let position_is_route = |d: &oteryn_world_bundle_compiler::compile::Diagnostic| {
        [QUAY, RADIANT]
            .iter()
            .any(|tile| (d.x, d.y, d.floor) == (tile.x, tile.y, tile.floor))
            || table
                .npcs
                .iter()
                .flat_map(|npc| &npc.placements)
                .any(|p| (d.x, d.y, d.floor) == (p.x, p.y, p.floor))
    };
    let bundle = super::source_world_crop::compile_regions(
        TilePos {
            x: QUAY.x,
            y: QUAY.y,
            floor: QUAY.floor,
        },
        TilePos {
            x: RADIANT.x,
            y: RADIANT.y + 1,
            floor: RADIANT.floor,
        },
        QUAY,
        native,
        position_is_route,
    )?;
    let cells = bundle
        .movement_cells(room.movement_cells())
        .map_err(debug)?;
    let frame = bundle.frame_binding_digest(world);
    let map = bundle.map_revision_digest();
    let start = (i32::from(QUAY.x), i32::from(QUAY.y), -i16::from(QUAY.floor));
    let room = room
        .bundle_view(
            cells.clone(),
            frame,
            map,
            crate::content::NativeEntryStart {
                x: start.0,
                y: start.1,
                floor: start.2,
            },
        )
        .ok_or("expedition bundle room")?;
    let pin = ChannelContentPin::from_activation(
        world,
        activated.activation_sequence(),
        activated.identity().server_artifact_digest(),
        activated.identity().client_artifact_digest(),
        frame,
        map,
        start,
    );
    let deps = Dependencies::with_content_and_capacity(
        pin,
        room.clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        4,
    )?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(active.identity().server_artifact_digest().as_slice())
        .bind(active.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&room));
    let quest = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    owner.quest_catalogue = Some(Arc::new(quest.catalogue().clone()));
    let catalogue = NpcDataCatalogue::load(
        content,
        std::ffi::OsStr::new("world"),
        npc_catalogue_preproduction_limits(),
    )
    .map_err(debug)?;
    let model = catalogue.service_model_for_project().map_err(debug)?;
    owner
        .states
        .chat
        .install_npc_talk(Arc::new(NpcTalkBook::from_model_with_native_quests(
            &model,
            &[ARDEN, MIRA],
        )));
    let session = deps.admitted.game_session_id;
    owner
        .states
        .chat
        .admit(session, "Expedition Explorer", owner.owner_now());
    owner.states.chat.set_npc_service(session);
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "current expedition fence")?
        .ok_or("live expedition session")?;
    let lease = crate::foundation::CharacterLease::new(
        crate::foundation::CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
        fence.character_lease_generation,
    )
    .map_err(debug)?;
    let [arden, mira] = {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(deps.actor, session, lease)
            .map_err(debug)?;
        for cell in [QUAY, RADIANT]
            .into_iter()
            .chain(table.npcs.iter().flat_map(|npc| {
                npc.placements.iter().map(|p| TilePos {
                    x: p.x,
                    y: p.y,
                    floor: p.floor,
                })
            }))
        {
            assert!(
                bundle.enterable(cell),
                "expedition cell is not enterable: {cell:?}"
            );
        }
        runtime
            .place_npcs(
                &table,
                |key| model.npcs().keys().any(|npc| npc.key == key),
                true,
            )
            .map_err(debug)?;
        [ARDEN, MIRA].map(|key| {
            runtime
                .visible_entities()
                .npcs
                .into_iter()
                .find(|npc| runtime.npc_key(npc.actor) == Some(key))
                .map(|npc| EntityRef {
                    identity: npc.actor.placement_identity(),
                    generation: npc.generation,
                })
                .ok_or("compiled expedition NPC")
        })
    };
    let arden = arden?;
    let mira = mira?;
    owner.admit_quest_session(&deps.admitted).await;
    let greeting = talk(&owner, &deps, arden, 1, "hi").await?;
    assert!(line(&greeting).contains("I keep the expedition register."));
    let brief = dispatch_talk(&owner, &deps, arden, 2, "briefing").await?;
    assert_eq!(brief.disposition, NpcIntentDisposition::Rejected);
    assert_eq!(
        line(&brief),
        "You need level 300 to register or sail from here. If you are already registered and meet that level, ask for the {radiant expedition}. To return, greet Mira Sedge one tile south of the landing. Say 'return', then 'mainland quay', then 'yes'."
    );
    let progress: Option<i64> = sqlx::query_scalar(
        "SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2",
    )
    .bind(id(41).as_slice())
    .bind(TRACK)
    .fetch_optional(&h.pool)
    .await?;
    assert_eq!(progress.unwrap_or_default(), 0);
    set_level(h, 300).await?;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("NPC clock")?;
    let no_quote = talk(&owner, &deps, arden, 3, "radiant expedition").await?;
    assert!(line(&no_quote).contains("don't sail there"));
    let brief = talk(&owner, &deps, arden, 4, "briefing").await?;
    let briefing = line(&brief);
    assert!(briefing.contains("entered your name"));
    assert!(briefing.contains("Say {radiant expedition}, then {yes}"));
    assert!(briefing.contains("Mira Sedge stands one tile south of where you land"));
    assert!(briefing.contains("say 'return', then 'mainland quay', then 'yes'"));
    set_level(h, 299).await?;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("NPC clock")?;
    let no_quote = talk(&owner, &deps, arden, 5, "radiant expedition").await?;
    assert!(line(&no_quote).contains("don't sail there"));
    set_level(h, 300).await?;
    let quote = talk(&owner, &deps, arden, 6, "radiant expedition").await?;
    assert_eq!(
        quote.conversation.and_then(|reply| reply.open),
        Some((arden, NpcConversationState::Confirming))
    );
    set_level(h, 299).await?;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("NPC clock")?;
    let refused = talk(&owner, &deps, arden, 7, "yes").await?;
    assert!(line(&refused).contains("don't sail there"));
    assert_at(&deps, QUAY).await?;
    let committed: i64 = sqlx::query_scalar("SELECT count(*) FROM game_newhaven_travel_receipts")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(committed, 0, "denied departures create no travel receipts");

    set_level(h, 300).await?;
    let quote = talk(&owner, &deps, arden, 8, "radiant expedition").await?;
    assert_eq!(
        quote.conversation.and_then(|reply| reply.open),
        Some((arden, NpcConversationState::Confirming))
    );
    talk(&owner, &deps, arden, 9, "yes").await?;
    assert_at(&deps, RADIANT).await?;

    tokio::time::sleep(Duration::from_millis(3100)).await;
    let greeting = talk(&owner, &deps, mira, 10, "hi").await?;
    assert!(line(&greeting).contains("I keep the return crossing."));
    assert!(line(&greeting).contains("{return}"));
    let directions = talk(&owner, &deps, mira, 11, "return").await?;
    assert!(line(&directions).contains("Your name is in the register"));
    assert!(line(&directions).contains("{mainland quay}"));
    let farewell = talk(&owner, &deps, mira, 12, "bye").await?;
    assert!(line(&farewell).contains("Travel safely"));
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_micros(
            oteryn_gameplay_npc::npc_command::RATE_WINDOW_MICROS,
        ))
        .ok_or("NPC clock")?;
    talk(&owner, &deps, mira, 13, "hi").await?;
    let directions = talk(&owner, &deps, mira, 14, "return").await?;
    assert!(line(&directions).contains("Your name is in the register"));
    // The dialogue commits quest receipts against the existing progression chain.
    // Apply the fixture level change only for the level-neutral crossing.
    set_level(h, 299).await?;
    let quote = talk(&owner, &deps, mira, 15, "mainland quay").await?;
    assert_eq!(
        quote.conversation.and_then(|reply| reply.open),
        Some((mira, NpcConversationState::Confirming))
    );
    talk(&owner, &deps, mira, 16, "yes").await?;
    assert_at(&deps, QUAY).await?;
    set_level(h, 300).await?;
    let receipts: Vec<(String, bool, bool, i64, bool)> = sqlx::query_as(
        "SELECT route, arrived_at IS NOT NULL, request_binding IS NOT NULL, fare_gold_units, fee_transaction_id IS NULL FROM game_newhaven_travel_receipts ORDER BY command_id",
    ).fetch_all(&h.pool).await?;
    assert_eq!(
        receipts,
        [
            (
                "oteryn:service.travel.arden_cole/radiant_expedition".into(),
                true,
                true,
                0,
                true
            ),
            (
                "oteryn:service.travel.mira_sedge/mainland_quay".into(),
                true,
                true,
                0,
                true
            ),
        ]
    );
    let track: i64 = sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2")
        .bind(id(41).as_slice()).bind(TRACK).fetch_one(&h.pool).await?;
    assert_eq!(track, 1);
    super::achievement_granters::assert_progress(h, SHIPS, 1249, false, "oteryn:npc-travel")
        .await?;
    Ok(())
}

async fn set_level(h: &Harness, level: i64) -> TestResult {
    let experience = 50 * (level.pow(3) - 6 * level.pow(2) + 17 * level - 12) / 3;
    super::classic_quest_parity_fixtures::set_test_level(h, level, experience).await
}

async fn assert_at(deps: &Dependencies, tile: TilePos) -> TestResult {
    let actual = deps
        .runtime
        .lock()
        .await
        .read_actor_position(deps.actor)
        .map_err(debug)?
        .position();
    assert_eq!(
        (actual.x, actual.y, actual.floor),
        (i32::from(tile.x), i32::from(tile.y), -i16::from(tile.floor))
    );
    Ok(())
}
