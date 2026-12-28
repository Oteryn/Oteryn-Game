//! Free-account route. Only the two carpet fares are prepared in the backpack.
//! Reposition between published NPCs and objects, but fly to Eclipse through Uzon.
use super::classic_quest_native_fixtures::{reward, use_tool, walkable};
use super::classic_quests_fixtures::{install_positions, progress, talk};
use super::fixture::{Harness, debug, id, run};
use super::l6_paradox_native_fixtures::at;
use super::m39_bone_journey_fixtures::carried;
use super::qengine_rewards_fixtures::{talk_outcome, wire_reward};
use super::{Dependencies, prepare_current_session};
use crate::foundation::{ChannelContentPin, WorldId};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use crate::map::overlay::TilePos;
use crate::map::view::{EntrySource, compose_tile};
use oteryn_protocol_oteryn::world_object::UseDisposition;

use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use oteryn_gameplay_quests::quest::{reward_callbacks, world_callbacks::Position};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;

const NAME: &str = "inquisition_recruitment_through_eclipse_flask";

#[test]
fn inquisition_recruitment_through_eclipse_flask() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = std::time::Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            run(async |admin| {
                super::reset();
                let h = Harness::create_quest_reward(admin, "inq_eclipse", true).await?;
                let result = scenario(&h).await;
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

fn contact(key: &str) -> TestResult<&'static reward_callbacks::RewardCallback> {
    let key = format!("oteryn:quest-reward/{key}");
    reward_callbacks::embedded_callbacks()?
        .iter()
        .find(|row| row.key == key)
        .ok_or_else(|| format!("missing contact {key}").into())
}

fn tile(pos: Position) -> TilePos {
    TilePos {
        x: pos.x,
        y: pos.y,
        floor: pos.floor,
    }
}

fn npc_position(key: &str) -> TestResult<Position> {
    let record = super::npc_placement_fixtures::published(key)?.ok_or("npc placement")?;
    let mut pos: Position = serde_json::from_value(record["cell"].clone())?;
    pos.floor = -pos.floor;
    Ok(pos)
}

async fn scenario(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("generation")?;

    let henricus = npc_position(&contact("inquisition-eclipse-start")?.npc)?;
    let start = Position {
        x: henricus.x + 1,
        ..henricus
    };
    let back = npc_position("oteryn:npc.uzon_back")?;
    let map = super::source_world_crop::node_regions(
        tile(Position {
            y: back.y,
            ..henricus
        }),
        tile(Position {
            y: henricus.y,
            ..back
        }),
        tile(start),
        generation.native_gameplay().ok_or("native")?,
    )?;
    let cells = map
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = map.frame_binding_digest(world_id);
    let entry = (
        i32::from(start.x),
        i32::from(start.y),
        -i16::from(start.floor),
    );
    let room = activated
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame,
            map.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: entry.0,
                y: entry.1,
                floor: entry.2,
            },
        )
        .ok_or("bundle room")?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        map.map_revision_digest(),
        entry,
    );
    let deps = Dependencies::with_content_and_capacity(
        pin,
        crate::content::qualify_native_entry_room(world_id).map_err(debug)?,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        16,
    )?;
    let (_, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await?;
    let premium = SpellPremiumCoordinator::new(
        std::sync::Arc::default(),
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.rooms = crate::gameplay_transport::SeamRooms::new(Some(&room), Some(&room));
    owner.quest_catalogue = Some(std::sync::Arc::new(
        oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
            .map_err(debug)?
            .catalogue()
            .clone(),
    ));
    let mut admitted = deps.admitted;
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), admitted.game_session_id);
    assert!(
        !owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("fence")?;
    let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;
    sqlx::query("INSERT INTO game_type2_audit_activation VALUES(1,now()) ON CONFLICT DO NOTHING")
        .execute(&h.pool)
        .await?;
    super::item_look_fixtures::seed_main_backpack(
        h,
        &[
            ("oteryn:item.tibia.i3035", 1),
            ("oteryn:item.tibia.i3031", 70),
        ],
    )
    .await?;
    super::qengine_outfit_stories_fixtures::seed_production_progression_context(
        h,
        &owner,
        admitted.game_session_id,
    )
    .await?;
    super::w11_journey_session::prepare(&deps, &owner, &mut admitted).await?;
    assert_eq!(
        super::l6_paradox_native_fixtures::at(&owner, &admitted).await?,
        start
    );
    Box::pin(play(&mut owner, &mut admitted, h)).await
}
async fn relocate(
    o: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    pos: Position,
) -> TestResult {
    super::l6_native_signs_fixtures::relocate(
        o,
        a.runtime_actor.ok_or("actor")?,
        a.game_session_id,
        pos,
    )
    .await
}

async fn approach(
    o: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    pos: Position,
) -> TestResult {
    let near = [
        Position {
            x: pos.x - 1,
            ..pos
        },
        Position {
            x: pos.x + 1,
            ..pos
        },
        Position {
            y: pos.y - 1,
            ..pos
        },
        Position {
            y: pos.y + 1,
            ..pos
        },
    ]
    .into_iter()
    .find(|&cell| walkable(o, cell))
    .ok_or_else(|| format!("no approach to {pos:?}"))?;
    relocate(o, a, near).await
}

fn ordinal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    pos: Position,
    appearance: u16,
) -> TestResult<u8> {
    let map = owner.bundle_map().ok_or("map")?;
    let ordinal = compose_tile(&map.overlay, &map.facts, tile(pos))
        .map_err(debug)?
        .ok_or("target tile")?
        .entries
        .iter()
        .find_map(|e| match e.source {
            EntrySource::Base { ordinal, .. } if e.facts.appearance_id == appearance => {
                Some(ordinal)
            }
            _ => None,
        })
        .ok_or("target appearance")?;
    Ok(ordinal)
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let eclipse = contact("inquisition-eclipse-start")?;
    assert_eq!(eclipse.quest, "oteryn:quest.the_inquisition_quest");
    let guards = ["walter", "kulag", "grof", "miles", "tim"];
    let mut keys = [eclipse.npc.as_str(); 8];
    keys[7] = "oteryn:npc.uzon_back";
    keys[6] = "oteryn:npc.uzon";
    for (slot, guard) in keys[1..].iter_mut().zip(guards) {
        *slot = &contact(&format!("qnpcfx-inquisition-{guard}_guard"))?.npc;
    }
    super::qd_world_fixtures::select_talk_capabilities(
        owner,
        a,
        &[
            3,
            4,
            6,
            11,
            15,
            18,
            25,
            oteryn_protocol_oteryn::presentation::CAPABILITY_PRESENTATION_V1,
        ],
    )?;
    let mut positions = [npc_position(keys[0])?; 8];
    for (pos, key) in positions.iter_mut().zip(keys) {
        *pos = npc_position(key)?;
    }
    let npcs = install_positions(owner, a, keys, positions).await?;
    let henricus = npcs[0];
    let authority = owner.character;
    let track = |suffix: &str| format!("{}{suffix}", super::questpc2_henricus_fixtures::PREFIX);
    let line = track("questline");
    let first = track("mission01");
    let second = track("mission02");
    assert_eq!(progress(owner, a, authority, &line).await?, 0);
    talk(owner, a, henricus, 31000, "hi").await?;
    talk(owner, a, henricus, 31001, "join").await?;
    talk(owner, a, henricus, 31002, "yes").await?;
    assert_eq!(progress(owner, a, authority, &line).await?, 1);
    let instructions = talk(owner, a, henricus, 31003, "mission").await?;
    assert!(instructions.iter().any(|s| s.contains("field guide")));
    assert_eq!(progress(owner, a, authority, &line).await?, 2);
    assert_eq!(progress(owner, a, authority, &first).await?, 1);
    talk(owner, a, henricus, 31004, "report").await?;
    let refusal = talk(owner, a, henricus, 31005, "yes").await?;
    assert!(
        refusal
            .iter()
            .any(|s| s == "You haven't done your mission yet.")
    );
    assert_eq!(progress(owner, a, authority, &line).await?, 2);
    assert_eq!(progress(owner, a, authority, &first).await?, 1);
    talk(owner, a, henricus, 31006, "bye").await?;

    for (i, (guard, npc)) in guards.into_iter().zip(&npcs[1..6]).enumerate() {
        approach(owner, a, positions[i + 1]).await?;
        let flag = format!("{guard}_guard");
        let callback = contact(&format!("qnpcfx-inquisition-{flag}"))?;
        let (result, _, _) = wire_reward(owner, a, *npc, callback, false).await?;
        assert_eq!(result, NpcIntentDisposition::Ok, "{guard}");
        assert_eq!(progress(owner, a, authority, &track(&flag)).await?, 1);
        assert_eq!(
            progress(owner, a, authority, &first).await?,
            i64::try_from(i)? + 2
        );
    }
    approach(owner, a, positions[0]).await?;
    talk(owner, a, henricus, 31007, "hi").await?;
    talk(owner, a, henricus, 31008, "report").await?;
    talk(owner, a, henricus, 31009, "yes").await?;
    assert_eq!(progress(owner, a, authority, &first).await?, 7);
    assert_eq!(progress(owner, a, authority, &line).await?, 3);
    assert_eq!(carried(h, 133).await?, 0);
    let instructions = talk(owner, a, henricus, 31010, "mission").await?;
    assert!(
        instructions.iter().any(|s| s.contains("Uzon")),
        "{instructions:?}"
    );
    assert_eq!(progress(owner, a, authority, &line).await?, 4);
    assert_eq!(progress(owner, a, authority, &second).await?, 1);
    assert_eq!(carried(h, 133).await?, 1);
    let receipts = || {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_character_quest_receipts")
            .fetch_one(&h.pool)
    };
    let before = receipts().await?;
    let replay = talk_outcome(owner, a, henricus, 31011, "mission").await?;
    assert!(!replay.inventory_changed);
    assert_eq!(receipts().await?, before, "cannot claim another flask");
    assert_eq!(carried(h, 133).await?, 1);
    assert_eq!(progress(owner, a, authority, &line).await?, 4);
    assert_eq!(progress(owner, a, authority, &second).await?, 1);
    talk(owner, a, henricus, 31012, "bye").await?;
    approach(owner, a, positions[6]).await?;
    talk(owner, a, npcs[6], 31013, "hi").await?;
    let flight = talk_outcome(owner, a, npcs[6], 31014, "eclipse").await?;
    assert!(!flight.inventory_changed);
    assert_eq!(carried(h, 133).await?, 1);

    assert_eq!(flight.disposition, NpcIntentDisposition::Ok);
    assert!(
        flight
            .conversation
            .is_some_and(|c| c.lines.iter().any(|s| s.contains("110 gold")))
    );
    assert_eq!(progress(owner, a, authority, &line).await?, 4);
    let routes: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../content/src/content/npc_catalogue/travel_routes.json"
    ))?;
    let route = routes
        .as_array()
        .ok_or("routes")?
        .iter()
        .find(|r| r["key"] == "oteryn:service.travel.uzon/eclipse")
        .ok_or("Eclipse")?;
    let landing = Position {
        x: serde_json::from_value(route["x"].clone())?,
        y: serde_json::from_value(route["y"].clone())?,
        floor: -serde_json::from_value::<i8>(route["floor"].clone())?,
    };
    let reply = talk(owner, a, npcs[6], 31015, "yes").await?;
    assert_eq!(at(owner, a).await?, landing, "{reply:?}");
    assert_eq!(carried(h, 3035).await?, 0);
    assert_eq!(carried(h, 3031).await?, 60);
    let brew =
        super::quest_world_callbacks_fixtures::callback("inquisition-eclipse-brew-32657-31927")?;
    // World startup supplies action 2000 on the four bare cauldron pieces.
    let piece = brew.selector.position.ok_or("cauldron")?;
    let index = ordinal(
        owner,
        piece,
        brew.selector.appearance.ok_or("cauldron appearance")?,
    )?;
    approach(owner, a, piece).await?;
    assert_eq!(
        use_tool(owner, a, 133, piece, index, 0).await?,
        UseDisposition::Committed
    );
    assert_eq!(carried(h, 133).await?, 0);
    assert_eq!(progress(owner, a, authority, &line).await?, 5);
    assert_eq!(progress(owner, a, authority, &second).await?, 2);
    let chest = super::quest_catalogue_chests_fixtures::cases_including(|k| {
        k.ends_with("the_inquisition_quest.witches_grimoire")
    })?
    .into_iter()
    .find(|c| c.servable && c.unique == 6270)
    .ok_or("grimoire")?;
    let (x, y, floor) = chest.position;
    let pos = Position { x, y, floor };
    approach(owner, a, pos).await?;
    let ordinal = ordinal(owner, pos, chest.appearance)?;
    assert_eq!(carried(h, 7874).await?, 0);
    reward(owner, a, pos, ordinal).await?;
    assert_eq!(carried(h, 7874).await?, 1);
    approach(owner, a, positions[7]).await?;
    tokio::time::sleep(std::time::Duration::from_millis(3100)).await;
    talk(owner, a, npcs[7], 31016, "hi").await?;
    // Fandom allows free accounts through mission three. Capture the shared route discrepancy.
    let reply = talk(owner, a, npcs[7], 31017, "passage").await?;
    eprintln!("Uzon return passage {reply:?}");
    assert!(
        reply.iter().any(|s| s.contains("premium account")),
        "{reply:?}"
    );
    assert_eq!(carried(h, 3031).await?, 60);
    assert_eq!(carried(h, 7874).await?, 1);
    assert_eq!(progress(owner, a, authority, &line).await?, 5);
    Ok(())
}
