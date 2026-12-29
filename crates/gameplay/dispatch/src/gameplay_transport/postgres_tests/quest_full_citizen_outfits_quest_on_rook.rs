//! Crystal 201189f8 norma.lua:80-118, seymour.lua:100-105 and amber.lua:71-122.
//! Follow Fandom's hat-first order using the shipped NPCs and native Rookgaard cells.
use super::qengine_outfit_stories_fixtures::{quantity, select_outfit_capabilities};
use super::qengine_rewards_fixtures::talk_outcome;
use oteryn_gameplay_quests::quest::reward_callbacks::{self, RewardCallback, StateCondition};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;

use super::fixture::{Harness, debug, id, run};
use super::quest_world_callbacks_fixtures::{input_item, local};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::starter_grant::StarterTemplate;
use crate::foundation::{ChannelRuntimeV1, NodeId, WorldId};
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};
use std::sync::Arc;

#[test]
fn citizen_rook_full_journey() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    let started = std::time::Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "citizen_rook",
        256 << 20,
        move || {
            run(async |_| {
                let h =
                    Harness::create_with_admission_seed(admin, "citizen_rook", true, false).await?;
                eprintln!("POSTGRES_DATABASE_READY citizen_rook");
                let result = journey(&h).await;
                h.cleanup().await?;
                result
            })
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED citizen_rook duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

fn world(
    [norma, seymour, amber]: [Position; 3],
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    use super::l6_world_pickups_fixtures::{NativeCrop, native_scene};
    macro_rules! crop {
        ($file:literal, $pos:expr, $x:expr, $y:expr) => {{
            let p = $pos;
            NativeCrop {
                bytes: include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../../content/world/placements/",
                    $file
                )),
                region: ((-p.floor) as u8, p.x / 256, p.y / 256),
                bounds: (p.x - $x, p.y - $y, p.x + $x, p.y + $y),
                start: (p.x, p.y),
                expected: Vec::new(),
            }
        }};
    }
    native_scene(
        native,
        vec![
            crop!("region-z07-x125-y125.b3", beside(norma), 1, 1),
            crop!("region-z07-x125-y125.b3", beside(seymour), 1, 1),
            crop!("region-z08-x125-y125.b3", beside(amber), 1, 1),
        ],
        &[],
    )
}

fn beside(p: Position) -> Position {
    Position { x: p.x + 1, ..p }
}

fn placement(key: &str) -> TestResult<Position> {
    let data = super::npc_placement_fixtures::published(key)?.ok_or("published NPC")?;
    let part = |name: &str| data["cell"][name].as_i64().ok_or("cell");
    Ok(Position {
        x: part("x")?.try_into()?,
        y: part("y")?.try_into()?,
        floor: (-part("floor")?).try_into()?,
    })
}

async fn journey(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
        world_id,
        "content-1",
    )?;
    let generation = controller.active().ok_or("production generation")?;
    let native = generation.native_gameplay().ok_or("native policies")?;
    let rows = reward_callbacks::load()?;
    let step = |suffix: &str| {
        let key = format!("oteryn:quest-reward/l6-citizen-rook-{suffix}");
        rows.iter().find(|r| r.key == key).ok_or("Citizen callback")
    };
    let hat = step("hat")?;
    let leather = step("backpack-materials")?;
    let backpack = step("backpack")?;
    let exchange: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/services/trade/exchanges.json"
    )))?;
    let keys = [
        hat.npc.as_str(),
        exchange["seymour"].as_str().ok_or("Seymour")?,
        backpack.npc.as_str(),
    ];
    let positions = [
        placement(keys[0])?,
        placement(keys[1])?,
        placement(keys[2])?,
    ];
    let start = beside(positions[0]);
    let map = world(positions, native)?;
    let timer = backpack.state_ops.first().ok_or("craft timer")?;
    let StateCondition::ElapsedAtLeast { seconds } = timer.from else {
        return Err("expected a crafting delay".into());
    };
    // Crystal amber.lua:80 checks strictly after the two-hour deadline.
    assert_eq!(seconds, 2 * 60 * 60 + 1);
    let cells = map
        .movement_cells(pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = map.frame_binding_digest(world_id);
    let room = pin
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame,
            map.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: i32::from(start.x),
                y: i32::from(start.y),
                floor: -i16::from(start.floor),
            },
        )
        .ok_or("journey room")?;
    let mut deps = Dependencies::with_content_and_capacity(
        pin.into_channel_pin(),
        crate::content::qualify_native_entry_room(world_id).map_err(debug)?,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        8,
    )?;
    let channel_pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        map.map_revision_digest(),
        (
            i32::from(start.x),
            i32::from(start.y),
            -i16::from(start.floor),
        ),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world_id,
        deps.admitted.channel_id,
        NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        8,
        channel_pin,
    )
    .map_err(debug)?;

    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(deps.actor, local(start))
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);

    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let mut owner = deps.owner(h, &authority);
    owner.premium_coordinator = Some(&premium);
    owner.active_generation = Some(generation);
    owner.rooms =
        crate::gameplay_transport::composed_test_owner::test_rooms(Some(&room), Some(&room));
    owner.movement_cells = (&cells).into();
    let quests = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    owner.quest_catalogue = Some(Arc::new(quests.catalogue().clone()));
    let log = oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&quests)?;
    owner.quest_log_content = Some(
        crate::gameplay_transport::quest_log::QuestLogLines::new(log.content)
            .ok_or("journey quest log")?,
    );
    let mut admitted = deps.admitted;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    owner.admit_premium(id(40), admitted.game_session_id);
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("quest fence")?
        .item_fence();
    admitted.item_fence = Some(fence);
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
    let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence,
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence,
            &NativeItemWeights(native),
            &StarterTemplate {
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    // The admission harness predates native appearance creation, and capability 25 reads it.
    let mut seed = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *seed)
        .await?;
    sqlx::query(
        "UPDATE game_character_roots SET sex=1 \
         WHERE character_id=encode($1,'hex')::uuid AND sex IS NULL",
    )
    .bind(id(41).as_slice())
    .execute(&mut *seed)
    .await?;
    seed.commit().await?;
    super::qengine_outfit_stories_fixtures::seed_production_progression_context(
        h,
        &owner,
        admitted.game_session_id,
    )
    .await?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;
    select_outfit_capabilities(&owner, &mut admitted)?;
    let [norma, seymour, amber] =
        super::classic_quests_fixtures::install_positions(&owner, &admitted, keys, positions)
            .await?;
    let mut command = 1000;
    macro_rules! say {
        ($npc:expr,$word:literal) => {{
            command += 1;
            let outcome = talk_outcome(&mut owner, &mut admitted, $npc, command, $word).await?;
            assert_eq!(
                outcome.disposition,
                NpcIntentDisposition::Ok,
                "{command} {}",
                $word
            );
            outcome
                .conversation
                .ok_or(concat!("missing reply: ", $word))?
                .lines
        }};
    }
    macro_rules! visit {
        ($p:expr) => {
            super::m01b_explore_fixtures::koshei::relocate(
                &owner,
                admitted.runtime_actor.ok_or("actor")?,
                admitted.game_session_id,
                beside($p),
            )
            .await?
        };
    }
    let present = exchange["present"].as_str().ok_or("present")?;
    let helmet = exchange["present_reward"].as_str().ok_or("helmet")?;
    assert_eq!(hat.quest, backpack.quest);
    assert_eq!(hat.quest, leather.quest);
    assert_eq!(hat.take.len(), 3);
    assert_eq!(leather.take.len(), 1);
    let initial: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_character_quest_tracks WHERE quest_key=$1")
            .bind(&hat.quest)
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(initial, 0);
    eprintln!("Starting {} without progress", hat.quest);
    say!(norma, "hi");
    say!(norma, "hat");
    let instructions = say!(norma, "yes");
    stage(h, step("hat-start")?, [1, 1]).await?;
    assert!(
        instructions
            .iter()
            .any(|line| line.contains("legion helmet")
                && line.contains("100 chicken feathers")
                && line.contains("50 honeycombs")),
        "{instructions:?}"
    );
    let recipe = say!(norma, "hat");
    assert!(
        recipe
            .iter()
            .any(|s| s.contains("legion helmet") && s.contains("100") && s.contains("50")),
        "{recipe:?}"
    );
    command += 1;
    assert_eq!(
        talk_outcome(&mut owner, &mut admitted, norma, command, "yes")
            .await?
            .disposition,
        NpcIntentDisposition::Rejected
    );
    stage(h, step("hat-start")?, [1, 1]).await?;
    grants(h, &[]).await?;
    say!(norma, "bye");

    // External supplies: the present box and the three tradeable creature products.
    visit!(positions[1]);
    input_item(
        &owner,
        fence,
        &Offering {
            position: beside(positions[1]),
            item: present.into(),
            count: 1,
        },
        101,
        true,
    )
    .await?;
    say!(seymour, "hi");
    say!(seymour, "present box");
    say!(seymour, "yes");
    assert_eq!(quantity(h, present).await?, 0);
    assert_eq!(quantity(h, helmet).await?, 1);
    say!(seymour, "bye");
    visit!(positions[0]);
    for (ordinal, item) in (102..).zip(
        hat.take
            .iter()
            .filter(|i| i.item != helmet)
            .chain(&leather.take),
    ) {
        input_item(
            &owner,
            fence,
            &Offering {
                position: start,
                item: item.item.clone(),
                count: item.count,
            },
            ordinal,
            true,
        )
        .await?;
        assert_eq!(quantity(h, &item.item).await?, i64::from(item.count));
    }
    say!(norma, "hi");
    say!(norma, "hat");
    say!(norma, "yes");
    stage(h, hat, [2, 0]).await?;
    for item in &hat.take {
        assert_eq!(quantity(h, &item.item).await?, 0);
    }
    grants(h, &[0, 2]).await?;
    say!(norma, "bye");

    visit!(positions[2]);
    say!(amber, "hi");
    say!(amber, "addon");
    let short_offer = say!(amber, "leather");
    say!(amber, "bye");
    say!(amber, "hi");
    say!(amber, "addon");
    assert_eq!(say!(amber, "minotaur leather"), short_offer);
    say!(amber, "yes");
    stage(h, step("backpack-start")?, [1, 1]).await?;
    say!(amber, "bye");
    say!(amber, "hi");
    let before = h.root.quest_clock_seconds().await?;
    say!(amber, "backpack");
    say!(amber, "yes");
    stage(h, leather, [2, 2]).await?;
    for item in &leather.take {
        assert_eq!(quantity(h, &item.item).await?, 0);
    }
    let stamp: i64 =
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(&timer.track)
            .fetch_one(&h.pool)
            .await?;
    let after = h.root.quest_clock_seconds().await?;
    assert!((before..=after).contains(&stamp));
    // Ten minutes short of the wait, so the test's own running time cannot complete it.
    let short = 600;
    assert!(i64::from(seconds) > short);
    super::classic_quests_fixtures::age_quest_track(h, &timer.track, i64::from(seconds) - short)
        .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    say!(amber, "bye");
    say!(amber, "hi");
    command += 1;
    assert_eq!(
        talk_outcome(&mut owner, &mut admitted, amber, command, "addon")
            .await?
            .disposition,
        NpcIntentDisposition::Rejected
    );
    stage(h, leather, [2, 2]).await?;
    grants(h, &[0, 2]).await?;
    say!(amber, "bye");
    super::classic_quests_fixtures::age_quest_track(h, &timer.track, short).await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    say!(amber, "hi");
    say!(amber, "addon");
    stage(h, backpack, [3, 4]).await?;
    grants(h, &[0, 1, 2]).await?;
    say!(amber, "bye");
    say!(amber, "hi");
    let refusal = say!(amber, "addon");
    assert!(
        refusal
            .iter()
            .any(|line| line.contains("one backpack per person")),
        "{refusal:?}"
    );
    stage(h, backpack, [3, 4]).await?;
    grants(h, &[0, 1, 2]).await
}

async fn stage(h: &Harness, row: &RewardCallback, expected: [i64; 2]) -> TestResult {
    assert_eq!(row.storage.len(), expected.len());
    for (track, value) in row.storage.iter().zip(expected) {
        let saved: i64 = sqlx::query_scalar(
            "SELECT value FROM game_character_quest_tracks WHERE quest_key=$1 AND track_key=$2",
        )
        .bind(&row.quest)
        .bind(&track.track)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(saved, value, "{}", track.track);
    }
    Ok(())
}

async fn grants(h: &Harness, bits: &[u8]) -> TestResult {
    let expected: Vec<_> = bits
        .iter()
        .map(|bit| format!("oteryn:outfit.citizen/quest-grant/{bit}"))
        .collect();
    let saved: Vec<String> = sqlx::query_scalar(
        "SELECT unlock_key FROM game_account_appearance_unlocks ORDER BY unlock_key",
    )
    .fetch_all(&h.pool)
    .await?;
    let receipts: Vec<String> = sqlx::query_scalar(
        "SELECT unlock_key FROM game_account_appearance_unlock_receipts ORDER BY unlock_key",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(saved, expected);
    assert_eq!(receipts, expected);
    let awards: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievements WHERE achievement_key = 'oteryn:achievement/exemplary_citizen'",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(awards, i64::from(bits.contains(&1) && bits.contains(&2)));
    Ok(())
}
