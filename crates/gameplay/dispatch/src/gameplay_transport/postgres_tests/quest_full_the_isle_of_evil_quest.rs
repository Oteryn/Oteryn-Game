//! Crystal 201189f8 Rapanaio and Scutty, with the market fish route from Fandom.
use super::classic_quest_native_fixtures::{use_object, walk_to, walkable};
use super::classic_quests_fixtures::{install_positions, progress, talk};
use super::fixture::{Harness, debug, id, run};
use super::m39_bone_journey_fixtures::carried;
use super::qengine_rewards_fixtures::talk_outcome;
use super::quest_world_callbacks_fixtures::{callback, input_item};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use super::{Dependencies, prepare_current_session};
use crate::foundation::{ChannelContentPin, WorldId};
use crate::gameplay_transport::{
    connection::FreshAdmissionAuthority,
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
};
use crate::map::overlay::TilePos;
use crate::map::view::{EntrySource, compose_tile};
use oteryn_gameplay_quests::quest::{
    isle_of_evil as isle, reward_callbacks,
    world_callbacks::{Offering, Position},
};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::time::Instant;

#[test]
fn rapanaio_to_scutty() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let name = "rapanaio_to_scutty";
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(name, 256 << 20, || {
            run(async |admin| {
                let h =
                    Harness::create_with_admission_seed(admin, "isle_of_evil_journey", true, false)
                        .await?;
                let result = scenario(&h).await;
                h.cleanup().await?;
                result
            })
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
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

const RAP: &str = "oteryn:npc.rapanaio";
const SCUTTY: &str = "oteryn:npc.scutty";

// Use the published Kazordoon region and the activation setup in quest_routes_fixtures.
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
    let rap = npc_position(RAP)?;
    let start = Position {
        x: rap.x - 1,
        ..rap
    };
    let scutty = npc_position(SCUTTY)?;
    let map = super::source_world_crop::compile_regions(
        tile(Position {
            floor: start.floor,
            ..scutty
        }),
        tile(Position {
            floor: scutty.floor,
            ..start
        }),
        tile(start),
        generation.native_gameplay().ok_or("native")?,
        |d| d.x == start.x && d.y == start.y && d.floor == start.floor,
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
        8,
    )?;
    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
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
        owner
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
    super::item_look_fixtures::seed_main_backpack(h, &[]).await?;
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
    // Wire capabilities from support/classic_quest_native_fixtures.rs:903-918.
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[
                4,
                6,
                11,
                oteryn_protocol_oteryn::world_spatial::CAPABILITY_PACED_MOVEMENT_V1,
                15,
                18,
                oteryn_protocol_oteryn::world_spatial::CAPABILITY_DIAGONAL_MOVEMENT_V1,
            ],
        )
        .ok_or("classic quest capabilities")?;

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

// These are the actual door bindings read by CharacterQuestState::meets_door_storage.
async fn door(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    action: u16,
) -> TestResult {
    let bindings: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../tools/content-schema/world-authoring/samples/quest-door-bindings.json"
    )))?;
    let row = bindings["bindings"]
        .as_array()
        .ok_or("bindings")?
        .iter()
        .find(|r| r["action"] == action)
        .ok_or("door")?;
    let (x, y, z): (u16, u16, i8) = serde_json::from_value(row["position"].clone())?;
    let pos = Position { x, y, floor: -z };
    let map = owner.bundle_map().ok_or("map")?;
    let entries = compose_tile(&map.overlay, &map.facts, tile(pos))
        .map_err(debug)?
        .ok_or("door tile")?
        .entries;
    let ordinal = entries
        .iter()
        .find_map(|e| match e.source {
            EntrySource::Base { ordinal, .. } if row["item"] == e.facts.appearance_id => {
                Some(ordinal)
            }
            _ => None,
        })
        .ok_or("published quest door")?;
    approach(owner, a, pos).await?;
    let outcome = use_object(owner, a, pos, ordinal).await?;
    eprintln!("Isle of Evil door {action}: {outcome:?}");
    assert_eq!(outcome, UseDisposition::Committed);
    assert_eq!(super::l6_paradox_native_fixtures::at(owner, a).await?, pos);
    Ok(())
}

async fn supplies(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    h: &Harness,
    at: Position,
) -> TestResult {
    let fence = owner
        .current_quest_fence(a.game_session_id)
        .await
        .map_err(|_| "fence")?
        .ok_or("fence")?;
    // Purchased fish, ten rum vials and one fruit juice. Only prepare item state.
    for n in 0..12 {
        let item = if n == 0 { 9307 } else { 2874 };
        input_item(
            owner,
            fence.item_fence(),
            &Offering {
                position: at,
                item: format!("oteryn:item.tibia.i{item}"),
                count: 1,
            },
            80 + n,
            true,
        )
        .await?;
    }
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let filled=sqlx::query("INSERT INTO game_item_fluid_states(item_instance_id,world_id,fluid_subtype,last_transaction_id)
      SELECT i.item_instance_id,i.world_id,CASE WHEN row_number() OVER (ORDER BY i.item_instance_id)=1 THEN 14 ELSE 13 END,i.minted_transaction_id
      FROM game_item_instances i JOIN game_item_container_entries e USING(item_instance_id)
      WHERE i.lifecycle=1 AND i.definition_production_key='oteryn:item.tibia.i2874'").execute(&mut *tx).await?;
    assert_eq!(filled.rows_affected(), 11);
    tx.commit().await?;
    Ok(())
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let book = isle::load()?;
    let [rap, scutty] = install_positions(
        owner,
        a,
        [RAP, SCUTTY],
        [npc_position(RAP)?, npc_position(SCUTTY)?],
    )
    .await?;
    macro_rules! stage {
        ($suffix:expr,$value:expr) => {
            assert_eq!(
                progress(
                    owner,
                    a,
                    owner.character,
                    &format!("{}{}", isle::PREFIX, $suffix)
                )
                .await?,
                $value,
                "{}",
                $suffix
            )
        };
    }
    stage!("questline", 0);
    talk(owner, a, rap, 600, "hi").await?;
    for (i, (word, line)) in [
        ("mission", 57),
        ("fight", 142),
        ("evil", 149),
        ("hunt", 155),
        ("ridicule", 162),
        ("truth", 165),
        ("isle of evil", 172),
        ("yes", 183),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            talk(owner, a, rap, 601 + u64::try_from(i)?, word).await?,
            book.reply(&format!("rapanaio:{line}"))
                .ok_or("reply")?
                .lines,
            "{word}"
        );
    }
    stage!("questline", 1);
    // The mission track that Rapanaio set opens the optional west room.
    door(owner, a, 42529).await?;
    let box_row = callback("isle-of-evil/book-box")?;
    let pos = box_row.selector.position.ok_or("west room box")?;
    let ordinal = u8::try_from(box_row.selector.ordinal.ok_or("box ordinal")?)?;
    let paper = box_row.item_reward().as_ref().ok_or("book reward")?;
    let text = paper
        .text
        .as_ref()
        .and_then(|t| t.root())
        .ok_or("book text")?;
    walk_to(owner, a, pos, 1).await?;
    assert_eq!(carried(h, 8748).await?, 0);
    assert_eq!(
        use_object(owner, a, pos, ordinal).await?,
        UseDisposition::Committed
    );
    assert_eq!(carried(h, 8748).await?, 1);
    let written: String = sqlx::query_scalar(
        "SELECT t.text FROM game_item_texts t JOIN game_item_instances i USING(item_instance_id)
         WHERE i.definition_production_key=$1 AND i.lifecycle=1 LIMIT 1",
    )
    .bind(&paper.item)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(written, text);
    assert!(matches!(
        use_object(owner, a, pos, ordinal).await?,
        UseDisposition::Rejected | UseDisposition::NothingToUse
    ));
    assert_eq!(carried(h, 8748).await?, 1);
    stage!("questline", 1);
    approach(owner, a, npc_position(RAP)?).await?;
    // Walking to the west room ended the conversation.
    talk(owner, a, rap, 609, "hi").await?;
    talk(owner, a, rap, 610, "mission").await?;
    talk(owner, a, rap, 611, "yes").await?;
    stage!("questline", 2);
    stage!("mission01", 1);
    assert_eq!(carried(h, 9306).await?, 1);
    talk_outcome(owner, a, rap, 612, "yes").await?;
    assert_eq!(carried(h, 9306).await?, 1);
    talk(owner, a, rap, 613, "mission").await?;
    assert_eq!(
        talk(owner, a, rap, 614, "yes").await?,
        ["Come back after finishing your mission."]
    );
    stage!("questline", 2);
    stage!("mission01", 1);
    let at = super::l6_paradox_native_fixtures::at(owner, a).await?;
    supplies(owner, a, h, at).await?;
    for (n, item, left) in [(1, 9307, 0), (2, 2874, 1), (3, 2874, 0)] {
        let id = 620 + n * 3;
        talk(owner, a, rap, id, "mission").await?;
        talk(owner, a, rap, id + 1, "yes").await?;
        let step = i64::try_from(n)? * 2;
        stage!("questline", step + 1);
        stage!(format!("mission0{n}"), 2);
        assert_eq!(carried(h, item).await?, left);
        talk(owner, a, rap, id + 2, "mission").await?;
        stage!("questline", step + 2);
        stage!(format!("mission0{}", n + 1), 1);
    }
    talk(owner, a, rap, 640, "bye").await?;
    approach(owner, a, npc_position(SCUTTY)?).await?;
    for (id, word) in [(641, "hi"), (642, "machine"), (643, "yes"), (644, "yes")] {
        talk(owner, a, scutty, id, word).await?;
    }
    stage!("mission04", 2);
    stage!("door_04", 1);
    assert_eq!(carried(h, 9234).await?, 1);
    door(owner, a, 42534).await?;
    stage!("mission04", 2);
    // Static check only. This run stops at the kennel door.
    let royal = reward_callbacks::load()?
        .into_iter()
        .find(|r| r.quest == isle::QUEST && r.completes)
        .ok_or("royal reward")?;
    assert_eq!(royal.experience, Some(6666));
    eprintln!("Verified Rapanaio deliveries and Scutty's hammer");
    Ok(())
}
