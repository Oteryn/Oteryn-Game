//! Bozo through the Jester Hat. One Premium character, real quest state. Travel, NPC staging, combat targets,
//! purchased tools, cloth, wine, flour, cash and sewing materials are fixture inputs.
use super::fixture::{Harness, debug, id, run};
use super::quest_world_callbacks_fixtures::{input_item, local, wire};
use super::questpc7_outfit_items_fixtures::quantity;
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::starter_grant::StarterTemplate;
use crate::foundation::{ChannelRuntimeV1, NodeId, WorldId};
use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAuthority, UseCommand,
};
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::gameplay_transport::item_view::ItemKey;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
};
use std::num::NonZeroU64;
use std::sync::Arc;

use oteryn_gameplay_quests::quest::world_callbacks::NativeSelector;

fn site(name: &str) -> TestResult<NativeSelector> {
    super::quest_world_callbacks_fixtures::callback(&format!("foolish-{name}"))?
        .selector
        .native
        .ok_or_else(|| "native quest site".into())
}

fn cat_door() -> TestResult<Position> {
    let data: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../tools/content-schema/world-authoring/samples/quest-door-bindings.json"
    )))?;
    let door = data["bindings"]
        .as_array()
        .ok_or("doors")?
        .iter()
        .find(|r| {
            r["track"]
                .as_str()
                .is_some_and(|s| s.ends_with("/queen_eloise_cat_door"))
        })
        .ok_or("cat door")?;
    let [x, y, z]: [u16; 3] = serde_json::from_value(door["position"].clone())?;
    Ok(at(x, y, -i8::try_from(z)?))
}
const BUSH: Position = at(32666, 32725, -7);
const CRYSTAL_GATE: Position = at(32628, 31863, -11);
const CRYSTAL_EXIT: Position = at(32801, 31766, -9);
const KING: Position = at(32983, 31732, -9);
const BOZO: Position = at(32313, 32183, -7);
const START: Position = at(32312, 32183, -7);
const MIRABELL: Position = at(33172, 31801, -6);
const BAKERY: Position = at(33171, 31801, -6);
const SLIME: Position = at(32405, 32159, -11);
fn chest(suffix: &str) -> TestResult<Position> {
    let data: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/native-reward-placement-aliases.json"
    )))?;
    let row = data["aliases"]
        .as_array()
        .ok_or("claim aliases")?
        .iter()
        .find(|row| row["claim"].as_str().is_some_and(|s| s.ends_with(suffix)))
        .ok_or("claim")?;
    let p = &row["project_position"];
    Ok(at(
        serde_json::from_value(p["x"].clone())?,
        serde_json::from_value(p["y"].clone())?,
        -serde_json::from_value::<i8>(p["z"].clone())?,
    ))
}

const fn at(x: u16, y: u16, floor: i8) -> Position {
    Position { x, y, floor }
}

#[test]
fn bozo_through_sulphur_slice() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    let started = std::time::Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "foolish-slice",
        256 << 20,
        move || {
            run(async |_| {
                let h = Harness::create_with_admission_seed(admin, "what_a_foolish", true, false)
                    .await?;
                eprintln!("POSTGRES_DATABASE_READY foolish-slice");
                let result = journey(&h).await;
                h.cleanup().await?;
                result
            })
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED foolish-slice duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    use super::l6_world_pickups_fixtures::{NativeCrop, native_scene_without};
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
    let mut first = crop!("region-z07-x126-y125.b3", BOZO, 2, 2);
    first.start = (START.x, START.y);
    native_scene_without(
        native,
        vec![
            first,
            crop!("region-z11-x127-y124.b3", CRYSTAL_GATE, 2, 2),
            crop!("region-z09-x128-y124.b3", CRYSTAL_EXIT, 2, 2),
            crop!("region-z09-x128-y123.b3", KING, 3, 3),
            crop!("region-z01-x129-y126.b3", site("age-cloth")?.position, 2, 1),
            crop!("region-z07-x127-y127.b3", BUSH, 1, 1),
            crop!(
                "region-z07-x126-y124.b3",
                site("seat-cushion")?.position,
                2,
                1
            ),
            crop!("region-z09-x126-y124.b3", cat_door()?, 2, 2),
            crop!(
                "region-z09-x126-y124.b3",
                site("cat-basket")?.position,
                2,
                2
            ),
            crop!(
                "region-z10-x125-y126.b3",
                site("collect-sulphur")?.position,
                1,
                1
            ),
            crop!(
                "region-z07-x126-y126.b3",
                site("cut-flower")?.position,
                2,
                2
            ),
            // One row north: the next one belongs to the Castle Residence house.
            crop!("region-z06-x129-y124.b3", MIRABELL, 2, 1),
            crop!("region-z11-x126-y125.b3", SLIME, 2, 2),
            crop!(
                "region-z07-x129-y124.b3",
                site("confiscate-pies-33190")?.position,
                3,
                2
            ),
            crop!(
                "region-z07-x126-y125.b3",
                site("swap-crates")?.position,
                2,
                2
            ),
            // Three rows south: the player uses the quest door from the outside.
            crop!("region-z04-x127-y125.b3", chest(".magical_watch")?, 2, 3),
            crop!(
                "region-z03-x127-y124.b3",
                site("watch-to-past")?.position,
                2,
                2
            ),
            crop!(
                "region-z13-x127-y124.b3",
                site("watch-to-present")?.position,
                4,
                3
            ),
        ],
        &[],
        // Four unbound scenery entries east and south of the crystal exit.
        &[15004, 15008, 15012],
    )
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
    let map = world(native)?;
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
                x: i32::from(START.x),
                y: i32::from(START.y),
                floor: -i16::from(START.floor),
            },
        )
        .ok_or("journey room")?;
    // Player, 17 NPCs, three earlier creatures and two waves of seven at the Orc King.
    const ACTORS: usize = 1 + 17 + 3 + 2 * 7;
    let mut deps = Dependencies::with_content_and_capacity(
        pin.into_channel_pin(),
        crate::content::qualify_native_entry_room(world_id).map_err(debug)?,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        ACTORS,
    )?;
    let channel_pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        map.map_revision_digest(),
        (
            i32::from(START.x),
            i32::from(START.y),
            -i16::from(START.floor),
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
        ACTORS,
        channel_pin,
    )
    .map_err(debug)?;
    runtime.use_classic_creature_deaths().map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(deps.actor, local(START))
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
                    // The 20-slot backpack holds the 18 wine vials once `stow_retained` puts the
                    // retained quest items in a second one. A 22-slot backpack is above the
                    // accepted 20-entry container bound and the starter grant refuses it.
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
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(&owner, &admitted).await?;
    super::qd_world_fixtures::select_talk_capabilities(
        &owner,
        &mut admitted,
        &[3, 4, 6, 11, 13, 14, 15, 16, 17, 18, 25],
    )?;
    exercise(h, &mut owner, &mut admitted).await
}

async fn exercise(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
) -> TestResult {
    let basket = super::quest_world_callbacks_fixtures::callback("foolish-cat-basket")?;
    let phase = &basket
        .storage
        .iter()
        .find(|s| s.track.ends_with("/questline"))
        .ok_or("phase")?
        .track;
    let near = |x, y| {
        at(
            START.x.wrapping_add_signed(x),
            START.y.wrapping_add_signed(y),
            START.floor,
        )
    };
    // Stage dialogue participants near Bozo. Mirabell stays in Edron.
    let [
        bozo,
        mirabell,
        carina,
        theodore,
        sam,
        kazzan,
        pino,
        recipients @ ..,
    ] = super::classic_quests_fixtures::install_positions(
        owner,
        a,
        [
            "oteryn:npc.bozo",
            "oteryn:npc.mirabell",
            "oteryn:npc.carina",
            "oteryn:npc.theodore_loveless",
            "oteryn:npc.sam",
            "oteryn:npc.kazzan",
            "oteryn:npc.pino",
            "oteryn:npc.ariella",
            "oteryn:npc.avar_tar",
            "oteryn:npc.hairycles",
            "oteryn:npc.hjaern",
            "oteryn:npc.lorbas",
            "oteryn:npc.markwin",
            "oteryn:npc.the_orc_king",
            "oteryn:npc.simon_the_beggar",
            "oteryn:npc.wyda",
            "oteryn:npc.yaman",
        ],
        [
            BOZO,
            MIRABELL,
            at(START.x - 1, START.y - 1, START.floor),
            at(START.x, START.y + 1, START.floor),
            near(-1, 0),
            near(0, -1),
            near(0, 2),
            near(-1, 1),
            near(1, 1),
            near(1, -1),
            near(2, 0),
            near(2, 1),
            near(2, -1),
            KING,
            near(1, 2),
            near(-1, 2),
            near(0, -2),
        ],
    )
    .await?;
    let fence = a.item_fence.ok_or("inventory fence")?;
    let guard_site = site("confiscate-pies-33190")?.position;
    let crate_site = site("swap-crates")?.position;
    let watch_site = chest(".magical_watch")?;
    let bed_site = site("watch-to-past")?.position;
    let past_site = site("watch-to-present")?.position;
    let beard_site = site("shave-emperor")?.position;
    let bag_site = chest(".bag_book_knife")?;
    let mut input = 100;
    macro_rules! stock {
        ($id:literal, $count:expr) => {{
            input += 1;
            input_item(
                owner,
                fence,
                &Offering {
                    position: START,
                    item: format!("oteryn:item.tibia.i{}", $id),
                    count: $count,
                },
                input,
                true,
            )
            .await?;
        }};
    }
    macro_rules! verify {
        ($phase:expr $(, $id:literal => $qty:expr)* $(,)?) => {{
            eprintln!("Checking phase {} at line {}", $phase, line!());
            assert_eq!(super::questpc7_ferumbras_fixtures::value(owner, a, phase).await?.max(0), $phase);
            $(assert_eq!(quantity(h, $id).await?, $qty, "item {} after phase {}", $id, $phase);)*
        }};
    }
    macro_rules! say {
        ($npc:expr, $words:expr $(, $confirmation:literal)?) => {{
            let command = a.continuity.next_command_id;
            super::grizzly_npc_fixtures::wire::talk(
                owner,
                a,
                $npc,
                &[(command, "hi"), (command + 1, $words) $(, (command + 2, $confirmation))?],
            )
            .await?;
        }};
    }
    macro_rules! move_to {
        ($p:expr) => {{
            // Between-location travel is fixture positioning. Quest movement uses STEP.
            let dest = $p;
            let actor = a.runtime_actor.ok_or("actor")?;
            let current = owner
                .runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?
                .position();
            if current != local(dest) {
                super::m01b_explore_fixtures::koshei::relocate(
                    owner,
                    actor,
                    a.game_session_id,
                    dest,
                )
                .await
                .map_err(|e| format!("travel to {dest:?}: {e}"))?;
            }
        }};
    }
    macro_rules! check_damage {
        ($kind:ident,$amount:expr) => {{
            use oteryn_gameplay_domain::domain::condition::{ConflictKey, DotElement};
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            let state = states
                .get(&runtime, a.runtime_actor.ok_or("actor")?, a.game_session_id)
                .ok_or("player")?;
            let condition = state
                .owned_conditions()
                .active_at(
                    ConflictKey::Element(DotElement::$kind),
                    owner.owner_now().get(),
                )
                .ok_or("expected damage")?;
            let Some(crate::foundation::DamageSchedule::Fixed { segments, .. }) =
                condition.definition().source_damage_schedule()
            else {
                return Err("fixed damage".into());
            };
            assert_eq!(
                segments.iter().map(|s| s.amount * s.count).sum::<u32>(),
                $amount
            );
        }};
    }
    stock!(3469, 1);
    verify!(0, 3469 => 1, 102 => 0);
    let start = a.continuity.next_command_id;
    super::grizzly_npc_fixtures::wire::talk(
        owner,
        a,
        bozo,
        &[
            (start, "hi"),
            (start + 1, "join"),
            (start + 2, "yes"),
            (start + 3, "yes"),
        ],
    )
    .await?;
    verify!(1, 3469 => 1, 102 => 0);
    let flower = site("cut-flower")?;
    move_to!(Position {
        x: flower.position.x + 1,
        ..flower.position
    });
    use_selected(
        owner,
        a,
        3469,
        Some((flower.position, flower.ordinal)),
        UseDisposition::Committed,
    )
    .await?;
    verify!(1, 3469 => 0, 102 => 1);
    stock!(3469, 1);
    verify!(1, 3469 => 1, 102 => 1);
    move_to!(START);
    say!(bozo, "mission", "yes");
    verify!(2, 102 => 0);
    say!(bozo, "mission");
    verify!(3, 135 => 1, 107 => 0);
    move_to!(SLIME);
    super::questpc7_goblin_fixtures::stalker_death(owner, a, "oteryn:creature.slime", SLIME, 700)
        .await?;
    verify!(3, 135 => 1, 107 => 0);
    selected_pair(h, owner, a, 135, instance(h, 2127).await?, 701).await?;
    verify!(3, 135 => 0, 107 => 1);
    check_damage!(Poison, 105);
    move_to!(START);
    say!(bozo, "mission", "yes");
    verify!(4, 107 => 0);
    say!(bozo, "mission");
    verify!(5, 119 => 0);
    stock!(3603, 24);
    stock!(3035, 8);
    move_to!(BAKERY);
    say!(mirabell, "12 pies");
    verify!(5,3603=>24,119=>0);
    say!(mirabell, "flour", "yes");
    verify!(5, 3603 => 0, 119 => 0);
    say!(mirabell, "12 pies", "yes");
    verify!(5, 119 => 1);
    assert_eq!(
        quantity(h, 3035).await? * 100 + quantity(h, 3031).await?,
        560
    );
    move_to!(START);
    for _ in 0..2 {
        let command = a.continuity.next_command_id;
        super::grizzly_npc_fixtures::wire::talk_with_final_reply(
            owner,
            a,
            pino,
            &[(command, "hi"), (command + 1, "kazordoon")],
            "I'm sorry but I don't sail there.",
        )
        .await?;
        verify!(5, 119 => 1);
        assert_eq!(
            quantity(h, 3035).await? * 100 + quantity(h, 3031).await?,
            560
        );
    }
    // Qualify for GCTS first, so only the cargo can refuse the paid step.
    let current_level:i64 = sqlx::query_scalar("SELECT level::bigint FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).fetch_one(&h.pool).await?;
    if current_level < 80 {
        super::questpc6_fibula_route_fixtures::level(owner, a, 80).await?;
    }
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h,
        owner,
        a,
        &[(
            "oteryn:quest-progress/quest/u9_60/bigfoots_burden/quest_line".into(),
            1,
        )],
        214,
    )
    .await?;
    owner.refresh_quest_session(a.game_session_id, false).await;
    stock!(16167, 1);
    let approach = at(CRYSTAL_GATE.x - 1, CRYSTAL_GATE.y, CRYSTAL_GATE.floor);
    move_to!(approach);
    for _ in 0..2 {
        super::questpc7_ferumbras_fixtures::step(
            owner,
            a,
            oteryn_protocol_oteryn::world_spatial::StepDirection::East,
        )
        .await?;
        position(owner, a, approach).await?;
        verify!(5,119=>1,16167=>1);
    }
    move_to!(at(guard_site.x, guard_site.y + 1, guard_site.floor));
    super::questpc7_ferumbras_fixtures::step(
        owner,
        a,
        oteryn_protocol_oteryn::world_spatial::StepDirection::North,
    )
    .await?;
    verify!(5, 119 => 0, 3135 => 1);
    move_to!(approach);
    super::questpc7_ferumbras_fixtures::step(
        owner,
        a,
        oteryn_protocol_oteryn::world_spatial::StepDirection::East,
    )
    .await?;
    position(owner, a, CRYSTAL_EXIT).await?;
    verify!(5,119=>0,16167=>0);
    let command = a.continuity.next_command_id;
    move_to!(START);
    super::grizzly_npc_fixtures::wire::talk_refused(
        owner,
        a,
        bozo,
        &[
            (command, "hi"),
            (command + 1, "mission"),
            (command + 2, "yes"),
        ],
    )
    .await?;
    verify!(5, 119 => 0);
    stock!(3603, 24);
    move_to!(BAKERY);
    say!(mirabell, "flour", "yes");
    verify!(5, 3603 => 0);
    say!(mirabell, "pies", "yes");
    verify!(5, 119 => 1);
    move_to!(at(guard_site.x, guard_site.y + 1, guard_site.floor));
    super::questpc7_ferumbras_fixtures::step(
        owner,
        a,
        oteryn_protocol_oteryn::world_spatial::StepDirection::North,
    )
    .await?;
    verify!(5, 119 => 0, 3135 => 2);
    move_to!(BAKERY);
    stock!(3603, 24);
    say!(mirabell, "flour", "yes");
    verify!(5, 3603 => 0);
    say!(mirabell, "pies", "yes");
    verify!(5, 119 => 1);
    move_to!(START);
    say!(bozo, "mission", "yes");
    verify!(6, 119 => 0);
    say!(bozo, "mission");
    verify!(7, 117 => 0);
    stock!(2854, 1);
    stow_retained(h, owner, a).await?;
    verify!(7, 3469 => 1, 3135 => 2);
    for _ in 0..18 {
        stock!(2874, 1);
    }
    fill_wine_stock(h).await?;
    say!(bozo, "wine", "yes");
    verify!(8, 2874 => 0, 117 => 1);
    move_to!(at(crate_site.x - 1, crate_site.y, crate_site.floor));
    use_selected(
        owner,
        a,
        117,
        Some((crate_site, 2)),
        UseDisposition::Committed,
    )
    .await?;
    verify!(8, 117 => 0, 118 => 1);
    move_to!(START);
    say!(bozo, "mission", "yes");
    verify!(9, 118 => 0);
    say!(bozo, "mission");
    verify!(10, 112 => 0);
    // The chest stands behind the quest door Bozo's mission opens. USE steps onto the doorway.
    let door = at(watch_site.x, watch_site.y + 1, watch_site.floor);
    move_to!(at(door.x, door.y + 1, door.floor));
    claim(owner, a, door).await?;
    position(owner, a, door).await?;
    claim(owner, a, watch_site).await?;
    verify!(10, 112 => 1);
    move_to!(START);
    say!(bozo, "mission", "yes");
    verify!(11, 112 => 1);
    let beside_bed = at(bed_site.x - 1, bed_site.y, bed_site.floor);
    move_to!(beside_bed);
    use_selected(owner, a, 112, Some((bed_site, 1)), UseDisposition::TooFar).await?;
    position(owner, a, beside_bed).await?;
    move_to!(bed_site);
    use_selected(owner, a, 112, None, UseDisposition::Committed).await?;
    verify!(11, 112 => 1);
    position(owner, a, past_site).await?;
    move_to!(at(bag_site.x - 1, bag_site.y, bag_site.floor));
    claim(owner, a, bag_site).await?;
    verify!(11, 2853 => 1, 2821 => 1, 3469 => 2);
    move_knife(h, owner, a).await?;
    verify!(11, 3469 => 2);
    move_to!(past_site);
    use_selected(
        owner,
        a,
        3469,
        Some((beard_site, 1)),
        UseDisposition::Committed,
    )
    .await?;
    verify!(11, 3469 => 2, 113 => 1);
    use_selected(owner, a, 112, None, UseDisposition::Committed).await?;
    verify!(11, 112 => 1, 113 => 1);
    position(owner, a, bed_site).await?;
    move_to!(START);
    say!(bozo, "mission", "yes");
    verify!(12, 113 => 0);
    let outfit = "jester outfit";
    for cloth in [5911, 5912, 5910] {
        input += 1;
        input_item(
            owner,
            fence,
            &Offering {
                position: START,
                item: format!("oteryn:item.tibia.i{cloth}"),
                count: 1,
            },
            input,
            true,
        )
        .await?;
        verify!(12);
    }
    stock!(5914, 1);
    let first = a.continuity.next_command_id;
    let terminal = first + 5;
    super::grizzly_npc_fixtures::wire::talk_with_final_reply(
        owner, a, bozo,
        &[(first,"hi"),(first+1,outfit),(first+2,"yes"),(first+3,"yes"),(first+4,"yes"),(terminal,"yes")],
        "That's it. Here is your jester outfit. It's admittedly a bit basic but maybe you'll earn some nice accessories soon. At least you are more fittingly dressed for your next missions now.",
    ).await?;
    for cloth in [5911, 5912, 5910] {
        assert_eq!(quantity(h, cloth).await?, 0);
    }
    verify!(13, 5914 => 0);
    // Replay the outfit confirmation on a new connection under the same command ingress.
    super::grizzly_npc_fixtures::wire::talk(owner, a, bozo, &[(terminal, "yes")]).await?;
    verify!(13, 5914 => 0);
    let next = a.continuity.next_command_id;
    super::grizzly_npc_fixtures::wire::talk_refused(
        owner,
        a,
        bozo,
        &[(next, "hi"), (next + 1, outfit)],
    )
    .await?;
    verify!(13, 5914 => 0);

    let outfits: i64 = sqlx::query_scalar("SELECT count(*) FROM game_account_appearance_unlocks WHERE unlock_key='oteryn:outfit.jester/quest-grant/0'")
        .fetch_one(&h.pool).await?;
    assert_eq!(outfits, 1);
    macro_rules! mission {
        ($n:literal $(, $yes:literal)?) => {{
            move_to!(START);
            say!(bozo,"mission" $(,$yes)?);
            verify!($n);
        }}
    }
    macro_rules! apply {
        ($name:literal,$item:literal,$dx:expr) => {{
            let target = site($name)?;
            let p = target.position;
            move_to!(Position {
                x: p.x.wrapping_add_signed($dx),
                ..p
            });
            use_selected(
                owner,
                a,
                $item,
                Some((p, target.ordinal)),
                UseDisposition::Committed,
            )
            .await?;
        }};
    }
    mission!(14);
    stock!(5878, 4);
    mission!(15, "yes");
    verify!(15,5878=>0);
    stock!(5879, 1);
    mission!(16, "yes");
    verify!(16,5879=>0);
    mission!(17);
    verify!(17,121=>1);
    apply!("seat-cushion", 121, 1);
    verify!(17,121=>0);
    mission!(18, "yes");
    mission!(19);
    let door = cat_door()?;
    move_to!(Position {
        y: door.y + 1,
        ..door
    });
    claim(owner, a, door).await?;
    position(owner, a, door).await?;
    let target = site("cat-basket")?;
    let p = target.position;
    move_to!(Position { x: p.x + 1, ..p });
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(1))
        .ok_or("basket USE cooldown")?;
    let payload =
        oteryn_protocol_oteryn::world_object::encode_use_intent(&object(owner, p, target.ordinal)?)
            .map_err(debug)?;
    let command = a.continuity.next_command_id;
    assert_eq!(
        oteryn_protocol_oteryn::world_object::decode_use_result(
            &wire(owner, a, command, 2, payload).await?
        )
        .map_err(debug)?,
        UseDisposition::Committed
    );
    verify!(19,123=>1);
    super::l6_world_pickups_fixtures::pickup_at(owner, a, p, "oteryn:item.tibia.i123", 1, false)
        .await?;
    move_to!(START);
    say!(carina, "mouse", "yes");
    verify!(19,123=>0);
    mission!(20, "yes");
    mission!(21);
    stock!(3468, 1);
    apply!("collect-sulphur", 3468, -1);
    verify!(21,124=>1);
    mission!(22, "yes");
    verify!(22,124=>0);
    // An empty hand and ordinary leaves must both be refused.
    let cmd = a.continuity.next_command_id;
    super::grizzly_npc_fixtures::wire::talk_refused(
        owner,
        a,
        bozo,
        &[(cmd, "hi"), (cmd + 1, "mission"), (cmd + 2, "yes")],
    )
    .await?;
    verify!(22,3129=>0,120=>0,141=>0,895=>0);
    journal(owner, a, false).await?;
    stock!(3129, 1);
    let cmd = a.continuity.next_command_id;
    super::grizzly_npc_fixtures::wire::talk_refused(
        owner,
        a,
        bozo,
        &[(cmd, "hi"), (cmd + 1, "mission"), (cmd + 2, "yes")],
    )
    .await?;
    verify!(22,3129=>1,120=>0,141=>0);
    move_to!(at(BUSH.x - 1, BUSH.y, BUSH.floor));
    use_selected(owner, a, 3469, Some((BUSH, 1)), UseDisposition::Committed).await?;
    verify!(22,3469=>2,120=>1,3129=>1);
    use_selected(owner, a, 3469, Some((BUSH, 1)), UseDisposition::Rejected).await?;
    verify!(22,3469=>2,120=>1,3129=>1);
    mission!(23, "yes");
    verify!(23,120=>0,3129=>1);
    mission!(24);
    verify!(24,141=>1);
    say!(theodore, "cigar", "yes");
    verify!(24,141=>0);
    let report = a.continuity.next_command_id + 2;
    mission!(25, "yes");
    verify!(25,895=>1);
    super::grizzly_npc_fixtures::wire::talk(owner, a, bozo, &[(report, "yes")]).await?;
    verify!(25,895=>1);
    let level:i64 = sqlx::query_scalar("SELECT level::bigint FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).fetch_one(&h.pool).await?;
    assert!(level >= 40, "mission nine level");
    mission!(26);
    verify!(26,135=>1);
    let stalker = "oteryn:creature.stalker";
    move_to!(SLIME);
    super::questpc7_goblin_fixtures::stalker_death(owner, a, stalker, SLIME, 730).await?;
    let blood = corpse(h, stalker).await?;
    selected_pair(h, owner, a, 135, blood, 731).await?;
    verify!(26,125=>1,135=>0);
    mission!(27, "yes");
    verify!(27,125=>0,135=>1);
    move_to!(SLIME);
    let flask = instance(h, 135).await?;
    pair_use(owner, a, flask, blood, 732, UseDisposition::Rejected).await?;
    verify!(27,135=>1,126=>0);
    let scout = "oteryn:creature.quara_constrictor_scout";
    super::questpc7_goblin_fixtures::stalker_death(owner, a, scout, SLIME, 733).await?;
    let body = corpse(h, scout).await?;
    pair_use(owner, a, flask, body, 734, UseDisposition::Committed).await?;
    verify!(27,135=>0,126=>1);
    pair_use(owner, a, flask, body, 734, UseDisposition::Committed).await?;
    verify!(27,135=>0,126=>1);
    mission!(28, "yes");
    verify!(28,126=>0);
    mission!(29);
    verify!(29,127=>1);
    let cmd = a.continuity.next_command_id;
    super::grizzly_npc_fixtures::wire::talk(
        owner,
        a,
        sam,
        &[
            (cmd, "hi"),
            (cmd + 1, "2000 steel shields"),
            (cmd + 2, "yes"),
            (cmd + 3, "yes"),
        ],
    )
    .await?;
    verify!(29,129=>1);
    selected_pair(h, owner, a, 127, instance(h, 129).await?, 735).await?;
    verify!(29,127=>0,129=>0,128=>1);
    say!(sam, "contract", "yes");
    verify!(29,128=>0);
    mission!(30, "yes");
    mission!(31, "yes");
    verify!(31,130=>10);
    // The Orc King's first greeting summons his guards and ends the conversation.
    let throne = at(KING.x + 1, KING.y, KING.floor);
    move_to!(throne);
    let first_visit = a.continuity.next_command_id;
    super::grizzly_npc_fixtures::wire::talk(owner, a, recipients[6], &[(first_visit, "hi")])
        .await?;
    verify!(31,130=>10);
    for (remaining, recipient) in (0..10).rev().zip(recipients) {
        move_to!(if recipient == recipients[6] {
            throne
        } else {
            START
        });
        let before = owner
            .runtime
            .lock()
            .await
            .current_live_creature_census()
            .map_err(debug)?
            .len();
        let delivered = a.continuity.next_command_id + 2;
        say!(recipient, "cookie", "yes");
        verify!(31,130=>remaining);
        if recipient == recipients[6] || recipient == recipients[8] {
            super::grizzly_npc_fixtures::wire::talk(owner, a, recipient, &[(delivered, "yes")])
                .await?;
            verify!(31,130=>remaining);
            if recipient == recipients[6] {
                assert_eq!(
                    owner
                        .runtime
                        .lock()
                        .await
                        .current_live_creature_census()
                        .map_err(debug)?
                        .len(),
                    before + 7
                );
            } else {
                check_damage!(Fire, 600);
            }
        }
    }
    mission!(32, "yes");
    mission!(33);
    stock!(5909, 5);
    mission!(34, "yes");
    verify!(34,5909=>0,142=>1);
    apply!("age-cloth", 142, 1);
    verify!(34,142=>0,143=>1);
    mission!(35, "yes");
    verify!(35,143=>0,144=>1,894=>0);
    let cmd = a.continuity.next_command_id;
    super::grizzly_npc_fixtures::wire::talk_refused(
        owner,
        a,
        bozo,
        &[(cmd, "hi"), (cmd + 1, "mission"), (cmd + 2, "yes")],
    )
    .await?;
    verify!(35,144=>1,894=>0);
    use_selected(owner, a, 144, None, UseDisposition::Committed).await?;
    {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let state = states
            .get(&runtime, a.runtime_actor.ok_or("actor")?, a.game_session_id)
            .ok_or("player state")?;
        let now = owner.owner_now().get();
        let conditions = state.owned_conditions();
        assert_eq!(conditions.outfit_at(now), Some(65));
        assert_eq!(conditions.outfit_at(now + 10_000_000), None);
    }
    let cmd = a.continuity.next_command_id;
    super::grizzly_npc_fixtures::wire::talk_with_final_reply(
        owner,
        a,
        kazzan,
        &[(cmd, "hi")],
        "WAAAAAHHH!!!",
    )
    .await?;
    let confirm = a.continuity.next_command_id + 2;
    mission!(36, "yes");
    verify!(36,894=>1,895=>1);
    super::grizzly_npc_fixtures::wire::talk(owner, a, bozo, &[(confirm, "yes")]).await?;
    verify!(36,894=>1,895=>1);
    let addons: Vec<String>=sqlx::query_scalar("SELECT unlock_key FROM game_account_appearance_unlock_receipts WHERE unlock_key LIKE 'oteryn:outfit.jester/quest-grant/%' ORDER BY unlock_key").fetch_all(&h.pool).await?;
    assert_eq!(
        addons,
        [
            "oteryn:outfit.jester/quest-grant/0",
            "oteryn:outfit.jester/quest-grant/1",
            "oteryn:outfit.jester/quest-grant/2"
        ]
    );
    for key in ["allow_cookies", "fool_at_heart", "perfect_fool"] {
        let earned: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1",
        )
        .bind(format!("oteryn:achievement/{key}"))
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(earned, 1, "{key} after replay");
    }
    journal(owner, a, true).await?;

    Ok(())
}

fn object(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    p: Position,
    ordinal: u8,
) -> TestResult<WorldObjectTarget> {
    use crate::map::view::MapFacts;
    let map = owner.bundle_map().ok_or("world map")?;
    let key = oteryn_world_bundle::bundle::placement_key(p.floor, p.x, p.y, ordinal)
        .ok_or("placement")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend(key.to_be_bytes());
    Ok(WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    })
}

async fn use_selected(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    item: u16,
    anchor: Option<(Position, u8)>,
    expected: UseDisposition,
) -> TestResult {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(1))
        .ok_or("USE cooldown clock")?;
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("item catalogue")?;
    let reference = native
        .item_index()
        .and_then(|index| {
            index.definition_ref(
                "Item",
                &format!("oteryn:item.tibia.i{item}"),
                "definition-r1",
            )
        })
        .ok_or("native source reference")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: anchor
            .map(|(p, ordinal)| object(owner, p, ordinal))
            .transpose()?
            .map(MapUseTarget::Object),
        use_with_position: None,
    })
    .map_err(debug)?;
    let (next, result, _) = super::item_craft_fixtures::exchange(
        owner,
        *a,
        a.continuity.next_command_id,
        &payload,
        Some(reference),
    )
    .await?;
    *a = next;
    assert_eq!(result, expected, "use item {item} at {anchor:?}");
    Ok(())
}

/// USE of the fixed object on `p`: a quest chest or a quest door.
async fn claim(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    p: Position,
) -> TestResult {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(1))
        .ok_or("chest cooldown clock")?;
    let payload = oteryn_protocol_oteryn::world_object::encode_use_intent(&object(owner, p, 1)?)
        .map_err(debug)?;
    let command = a.continuity.next_command_id;
    assert_eq!(
        oteryn_protocol_oteryn::world_object::decode_use_result(
            &wire(owner, a, command, 2, payload).await?
        )
        .map_err(debug)?,
        UseDisposition::Committed
    );
    Ok(())
}

async fn position(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    expected: Position,
) -> TestResult {
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(a.runtime_actor.ok_or("actor")?)
            .map_err(debug)?
            .position(),
        local(expected)
    );
    Ok(())
}

async fn selected_pair(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    source: u16,
    target: [u8; 16],
    command: u64,
) -> TestResult {
    let tool = instance(h, source).await?;
    pair_use(owner, a, tool, target, command, UseDisposition::Committed).await
}

async fn corpse(h: &Harness, race: &str) -> TestResult<[u8; 16]> {
    let bytes:Vec<u8>=sqlx::query_scalar("SELECT uuid_send(item_instance_id) FROM game_corpse_source_races JOIN game_item_ground_locations USING(item_instance_id) WHERE race_key=$1 LIMIT 1").bind(race).fetch_one(&h.pool).await?;
    bytes.try_into().map_err(|_| "corpse identity".into())
}

async fn pair_use(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    tool: [u8; 16],
    target: [u8; 16],
    command: u64,
    expected: UseDisposition,
) -> TestResult {
    let outcome = owner
        .use_quest_tool(
            a.runtime_actor.ok_or("actor")?,
            action(a, command)?,
            UseIntent {
                target: UseTarget::Item(NonZeroU64::MIN),
                use_with: None,
                use_with_map_item: Some(MapUseTarget::Item(
                    NonZeroU64::new(2).ok_or("corpse handle")?,
                )),
                use_with_position: None,
            },
            Some(ItemKey::Instance(tool)),
            Some(ItemKey::Instance(target)),
            None,
        )
        .await
        .map_err(|()| "tool USE")?
        .ok_or("tool dispatch")?;
    assert_eq!(outcome.disposition, expected, "pair use {command}");
    Ok(())
}

async fn instance(h: &Harness, item: u16) -> TestResult<[u8; 16]> {
    let bytes: Vec<u8> = sqlx::query_scalar("SELECT uuid_send(item_instance_id) FROM game_item_instances WHERE lifecycle=1 AND definition_production_key=$1 ORDER BY item_instance_id LIMIT 1")
        .bind(format!("oteryn:item.tibia.i{item}")).fetch_one(&h.pool).await?;
    bytes
        .try_into()
        .map_err(|_| "item instance identity".into())
}

fn action(a: &AdmittedSession, command_id: u64) -> TestResult<UseCommand> {
    Ok(UseCommand {
        game_session_id: a.game_session_id,
        command_id,
        item_fence: Some(a.item_fence.ok_or("item fence")?),
    })
}

async fn fill_wine_stock(h: &Harness) -> TestResult {
    // Trade stock is a fixture input. Bozo must consume the exact wine subtype.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let rows = sqlx::query("INSERT INTO game_item_fluid_states(item_instance_id,world_id,fluid_subtype,last_transaction_id) SELECT item_instance_id,world_id,2,game_character_uuid_v7() FROM game_item_instances WHERE lifecycle=1 AND definition_production_key='oteryn:item.tibia.i2874'")
        .execute(&mut *tx).await?;
    assert_eq!(rows.rows_affected(), 18);
    tx.commit().await?;
    Ok(())
}

/// Moves every retained item (knife, pie leftovers and change) into the carried second backpack.
async fn stow_retained(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
) -> TestResult {
    use crate::gameplay_transport::item_move::{LoopMove, LoopMoveResult, LoopTarget};
    let carried: Vec<(Vec<u8>, String)> = sqlx::query_as(
        "SELECT uuid_send(i.item_instance_id), i.definition_production_key
         FROM game_item_container_entries e JOIN game_item_instances i USING (item_instance_id)
         WHERE i.lifecycle=1 ORDER BY e.placement_ordinal",
    )
    .fetch_all(&h.pool)
    .await?;
    let mut bag = None;
    let mut retained = Vec::new();
    for (bytes, key) in carried {
        let item: [u8; 16] = bytes.try_into().map_err(|_| "retained item identity")?;
        if key == "oteryn:item.tibia.i2854" {
            assert!(bag.replace(item).is_none(), "one second backpack");
        } else {
            retained.push((item, key));
        }
    }
    let bag = bag.ok_or("second backpack")?;
    for (command, (item, key)) in (710..).zip(retained) {
        let result = owner
            .move_loop_item(
                a.runtime_actor.ok_or("actor")?,
                action(a, command)?,
                LoopMove {
                    item: ItemKey::Instance(item),
                    target: LoopTarget::Container(ItemKey::Instance(bag)),
                    count: None,
                    slot: None,
                },
            )
            .await;
        assert_eq!(result, LoopMoveResult::Committed, "stow {key}");
    }
    Ok(())
}

async fn move_knife(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
) -> TestResult {
    use crate::gameplay_transport::item_move::{LoopMove, LoopMoveResult, LoopTarget};
    let bytes: Vec<u8> = sqlx::query_scalar(
        "SELECT uuid_send(knife.item_instance_id)
         FROM game_item_nested_entries edge
         JOIN game_item_instances knife USING (item_instance_id)
         JOIN game_item_instances bag ON bag.item_instance_id=edge.parent_item_instance_id
         WHERE knife.definition_production_key='oteryn:item.tibia.i3469'
           AND bag.definition_production_key='oteryn:item.tibia.i2853'",
    )
    .fetch_one(&h.pool)
    .await?;
    let item = bytes.try_into().map_err(|_| "nested knife identity")?;
    let result = owner
        .move_loop_item(
            a.runtime_actor.ok_or("actor")?,
            action(a, 702)?,
            LoopMove {
                item: ItemKey::Instance(item),
                target: LoopTarget::MainBackpack,
                count: None,
                slot: None,
            },
        )
        .await;
    assert_eq!(result, LoopMoveResult::Committed);
    Ok(())
}

async fn journal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    completed: bool,
) -> TestResult {
    use oteryn_protocol_oteryn::quest_log::{
        COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView, STATE_DOMAIN_QUEST_LOG,
        decode_quest_log, encode_quest_log_query,
    };
    let quest = super::quest_world_callbacks_fixtures::callback("foolish-cat-basket")?.quest;
    let quests = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    let journal = oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&quests)?;
    let index = u32::try_from(
        journal
            .content
            .active()
            .quests()
            .iter()
            .position(|row| row.key == quest)
            .ok_or("quest journal index")?,
    )?;
    let payload =
        encode_quest_log_query(&QuestLogQuery::Quest { quest_index: index }).map_err(debug)?;
    let packet = oteryn_protocol_oteryn::encode_client_command(
        1,
        &oteryn_protocol_oteryn::ClientCommandValue {
            command_id: a.continuity.next_command_id,
            command_type: COMMAND_TYPE_QUEST_LOG_QUERY,
            payload: &payload,
        },
    )
    .map_err(debug)?;
    let mut framed = u32::try_from(packet.len())?.to_be_bytes().to_vec();
    framed.extend(packet);
    let (end, output) =
        super::weather_wire_fixtures::fixture_access::serve_input_session(owner, *a, &framed)
            .await?;
    let crate::gameplay_transport::connection::ConnectionEnd::AdmittedThenDisconnected(next) = end
    else {
        return Err("journal connection".into());
    };
    *a = next;
    let mut reader = output.as_slice();
    while !reader.is_empty() {
        let frame = crate::gameplay_transport::tcp_tls::read_frame(&mut reader).await?;
        let envelope = oteryn_protocol_oteryn::decode_wire_envelope(&frame)?;
        if envelope.message_type() == oteryn_protocol_oteryn::MessageType::StateDelta {
            let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload())?;
            if delta.domain_id == STATE_DOMAIN_QUEST_LOG
                && let Some(QuestLogView::Line(line)) =
                    decode_quest_log(delta.payload).map_err(debug)?.view
            {
                assert_eq!(line.quest_index, index);
                if completed {
                    assert!(line.completed, "Bozo awarded the hat");
                } else {
                    assert!(!line.completed, "mission eight still needs the leaves");
                }
                assert!(
                    line.missions.iter().filter(|mission| mission.done).count() >= 7,
                    "the journal must record the first seven missions"
                );
                return Ok(());
            }
        }
    }
    Err("terminal journal missing from LOG response".into())
}
