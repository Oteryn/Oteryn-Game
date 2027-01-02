//! The Bone Master and carried documents on the production catalogue and World.
use super::fixture::{Harness, debug, id};
use super::full_world_support::{
    ChannelContentPin, FreshAdmissionAuthority, NativeItemWeights, SelectedCapabilities,
};
use super::qengine_outfit_stories_fixtures::{earn_level, supply};
use super::qengine_rewards_fixtures::{wire_conversation, wire_reward};
use super::qengine_voucher_stories_fixtures::{mask, mint_at, quantity, use_native};
use super::quest_world_callbacks_fixtures::{input_item, local, wire};
use super::{AdmittedSession, ComposedFreshAdmission, full_world_support::MovementLocalPosition};
use crate::content::{CollisionClass, LogicalCell};
use crate::map::view::MapFacts;
use oteryn_gameplay_quests::quest::{dreamer_fire_bug, world_callbacks::Offering};
use oteryn_protocol_oteryn::{
    world_object::{WorldObjectTarget, decode_use_result, encode_use_intent},
    world_spatial::{StepDirection, StepDisposition},
};
use std::{
    collections::{BTreeMap, VecDeque},
    time::Duration,
};

use super::{Dependencies, TestResult, prepare_current_session};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state, reward_callbacks, world_callbacks::Position,
};
use oteryn_protocol_oteryn::{npc_service::NpcIntentDisposition, world_object::UseDisposition};
use std::{sync::Arc, time::Instant};

const NAME: &str = "brotherhood_outfits_full_journey";

#[test]
fn brotherhood_outfits_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    use super::kill_reward_e2e_fixtures::scenario_thread;
    let started = Instant::now();
    let result =
        scenario_thread::run_async_with_stack(scenario_thread::LARGE_STACK_BYTES, async |admin| {
            let harness = Harness::create_appearance(admin, NAME).await?;
            scenario_thread::with_fixture(harness, exercise).await
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

async fn exercise(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let callbacks = reward_callbacks::offered_for(lowered.catalogue())?;
    let find = |stage: &str| {
        callbacks
            .iter()
            .find(|c| c.key == format!("oteryn:quest-reward/l10-brotherhood-{stage}"))
            .ok_or("Brotherhood callback")
    };
    let join = find("join-after-report")?;
    let report = callbacks
        .iter()
        .find(|row| row.key == "oteryn:quest-reward/dreamers-challenge/report")
        .ok_or("Dreamer report")?;
    let (bytes, _) = super::qc_pinned_world::artifact()?;
    let placements = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?.npcs;
    drop(bytes);
    let placement = |key: &str| -> TestResult<Position> {
        let row = placements
            .npcs
            .iter()
            .find(|npc| npc.key == key)
            .ok_or("order master")?;
        let [cell] = row.placements.as_slice() else {
            return Err("ambiguous order master placement".into());
        };
        Ok(Position {
            x: cell.x,
            y: cell.y,
            floor: cell.floor,
        })
    };
    let at = placement(&join.npc)?;
    let dream = placement(&report.npc)?;
    let catalogue = Arc::new(lowered.catalogue().clone());
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, active_pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active production content")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;

    let rooms: Vec<_> = (32720..=33008)
        .step_by(32)
        .flat_map(|x| (32192..=32384).step_by(32).map(move |y| (x, y)))
        .collect();

    let world = super::qc_pinned_world::world_near(native, &rooms)?;
    let cells = world
        .movement_cells(active_pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = world.frame_binding_digest(world_id);
    let server = generation.identity().server_artifact_digest();
    let client = generation.identity().client_artifact_digest();
    let start = local(START);
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        server,
        client,
        frame,
        world.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let deps = Dependencies::with_content_and_capacity(
        pin,
        active_pin.qualified_room().clone(),
        native.spell_book().clone(),
        16,
    )?;
    let combat_room = active_pin
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame,
            world.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: start.x,
                y: start.y,
                floor: start.floor,
            },
        )
        .ok_or("field rune room")?;
    let mut owner = deps.owner(h, &authority);
    owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&combat_room));
    owner.active_generation = Some(generation);
    owner.quest_catalogue = Some(catalogue);
    super::dreamer_room_fixtures::field_policy(&mut owner, &deps.admitted)?;
    owner.movement_cells = (&cells).into();
    let mut admitted = deps.admitted;
    deps.runtime
        .lock()
        .await
        .initialize_pinned_test_position(deps.actor, start)
        .map_err(debug)?;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("journey character fence")?;
    deps.bind_lease(fence.item_fence()).await?;
    admitted.item_fence = Some(fence.item_fence());
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(server.as_slice()).bind(client.as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
    let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            server,
            fresh.operation(),
        )
        .await
        .map_err(debug)?;
    let template = crate::durability::starter_grant::StarterTemplate {
        definition: super::viola_book_fixtures::definition(2854),
        ..crate::durability::starter_grant::StarterTemplate::main()
    };
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &NativeItemWeights(native),
            &template,
        )
        .await
        .map_err(debug)?;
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
    owner.premium_coordinator = Some(&premium);
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        &offered,
        &[
            3,
            4,
            6,
            11,
            12,
            13,
            14,
            15,
            16,
            18,
            oteryn_protocol_oteryn::world_object::CAPABILITY_RUNE_USE_V1,
            25,
            30,
            oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_STACK_COUNT_V1,
            oteryn_protocol_oteryn::world_object::CAPABILITY_FIELD_RUNES_V1,
        ],
    )
    .ok_or("journey capabilities")?;
    deps.initialize(&owner).await;
    super::qengine_outfit_stories_fixtures::seed_production_progression_context(
        h,
        &owner,
        admitted.game_session_id,
    )
    .await?;
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;
    owner.states.chat.admit(
        admitted.game_session_id,
        "Brotherhood witness",
        owner.owner_now(),
    );

    // Follow the chosen Dreamer's Challenge route. Only supplies come from
    // outside, including the stack on the floor for the collection objective.
    for (serial, item) in [(60, 3595), (61, 5467), (62, 6299)] {
        input_item(
            &owner,
            fence.item_fence(),
            &Offering {
                position: START,
                item: item_key(item),
                count: 1,
            },
            serial,
            true,
        )
        .await?;
    }
    let mut parent = Parent { owner, admitted };
    Box::pin(parent.puzzles(h)).await?;
    // The sacrifice teleport lands on the Dream Master's published cell.
    parent.arrived(dream).await?;
    let pickup = Position {
        y: dream.y + 1,
        ..dream
    };
    parent.walk(pickup, 0).await?;
    let Parent {
        mut owner,
        mut admitted,
    } = parent;
    let [master, npc] = super::classic_quests_fixtures::install_positions(
        &owner,
        &admitted,
        [&report.npc, &join.npc],
        [dream, at],
    )
    .await?;
    let (accepted, _, _) = wire_conversation(
        &mut owner,
        &mut admitted,
        master,
        report,
        false,
        vec!["hi", "nightmare knights"],
    )
    .await?;
    assert_eq!(accepted, NpcIntentDisposition::Ok);
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("essence pickup fence")?;
    input_item(
        &owner,
        fence.item_fence(),
        &Offering {
            position: pickup,
            item: item_key(6499),
            count: 100,
        },
        63,
        false,
    )
    .await?;
    owner.states.loop_ground.invalidate();
    let mut parent = Parent { owner, admitted };
    Box::pin(parent.pickup_essences(pickup)).await?;
    let Parent {
        mut owner,
        mut admitted,
    } = parent;
    let (accepted, _, _) = wire_conversation(
        &mut owner,
        &mut admitted,
        master,
        report,
        false,
        vec!["hi", "advancement", "yes"],
    )
    .await?;
    assert_eq!(accepted, NpcIntentDisposition::Ok);
    assert_eq!(quantity(h, 6499).await?, 0);
    assert_eq!(quantity(h, 768).await?, 1);
    let follower = || async {
        sqlx::query_scalar::<_,sqlx::types::Uuid>(
            "SELECT i.item_instance_id FROM game_item_instances i JOIN game_item_container_entries e USING(item_instance_id) WHERE e.character_id=encode($1,'hex')::uuid AND i.definition_production_key=$2 AND i.lifecycle=1 LIMIT 1"
        ).bind(id(41).as_slice()).bind(item_key(768)).fetch_one(&h.pool).await
    };
    let original = follower().await?;
    super::l6_native_signs_fixtures::relocate(
        &owner,
        admitted.runtime_actor.ok_or("actor")?,
        admitted.game_session_id,
        Position { y: at.y + 1, ..at },
    )
    .await?;
    use_native(&owner, &mut admitted, 768, UseDisposition::Rejected).await?;
    assert_eq!(
        quantity(h, 768).await?,
        1,
        "unpledged player retains the original document"
    );
    // Match Nightmare's capacity for the same final hand-in of 1,500 essences.
    earn_level(&owner, &admitted, &authority, 150).await?;
    let mut bags = vec![];
    let mut ordinal = 700;
    let outfit = "oteryn:outfit.brotherhood";
    let achievement = |key: &'static str| async move {
        sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_account_achievements WHERE account_id=encode($1,'hex')::uuid AND achievement_key=$2")
            .bind(id(40).as_slice()).bind(format!("oteryn:achievement/{key}")).fetch_one(&h.pool).await
    };
    // Crystal the_bone_master.lua and actions_documents.lua. Redeem each
    // document at its first legal rank, before paying for the next one.
    for (rank, stage, price, document) in [
        (1, "join-after-report", 0, Some((768, 0))),
        (2, "officer", 500, Some((769, 1))),
        (3, "leader", 1000, Some((770, 3))),
        (4, "dread-lord", 1500, None),
    ] {
        let reward = find(stage)?;
        assert_eq!(reward.quest, join.quest);
        let track = &join.storage[0].track;
        if price > 0 {
            let (refused, _, _) =
                wire_reward(&mut owner, &mut admitted, npc, reward, false).await?;
            assert_eq!(refused, NpcIntentDisposition::Rejected, "missing essences");
            assert_eq!(
                super::classic_quests_fixtures::progress(&owner, &admitted, &authority, track)
                    .await?,
                rank - 1
            );
            let [cost] = reward.take.as_slice() else {
                return Err("essence cost".into());
            };
            assert_eq!(cost.item, "oteryn:item.tibia.i6499");
            assert_eq!(i64::from(cost.count), price);
            supply(&owner, &admitted, h, cost, &mut bags, &mut ordinal).await?;
        }
        let before = quantity(h, 6499).await?;
        let (result, _, _) = if rank == 1 {
            wire_conversation(
                &mut owner,
                &mut admitted,
                npc,
                reward,
                false,
                vec!["hi", "join", "yes", "yes"],
            )
            .await?
        } else {
            wire_reward(&mut owner, &mut admitted, npc, reward, false).await?
        };
        assert_eq!(result, NpcIntentDisposition::Ok, "{stage}");
        assert_eq!(quantity(h, 6499).await?, before - price);
        assert_eq!(
            super::classic_quests_fixtures::progress(&owner, &admitted, &authority, track).await?,
            rank
        );
        assert_eq!(achievement("bone_brother").await?, 1);
        assert_eq!(achievement("skull_and_bones").await?, i64::from(rank == 4));
        assert_eq!(achievement("dread_lord").await?, i64::from(rank == 4));
        assert_eq!(quantity(h, 6432).await?, i64::from(rank >= 3));
        assert!(
            h.root
                .read_character_quest_state(&authority, fence.character_id)
                .await
                .map_err(debug)?
                .meets_door_storage(41014)
        );
        if let Some((item, bits)) = document {
            if rank == 1 {
                assert_eq!(
                    follower().await?,
                    original,
                    "pledge must keep the original Follower"
                );
            }
            assert_eq!(quantity(h, item).await?, 1);
            use_native(&owner, &mut admitted, item, UseDisposition::Committed).await?;
            assert_eq!(quantity(h, item).await?, 0);
            mask(&owner, &admitted, outfit, bits).await?;
            let complete: bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_quest_states WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2 AND completed_character_revision IS NOT NULL)")
               .bind(id(41).as_slice()).bind(&join.quest).fetch_one(&h.pool).await?;
            assert_eq!(complete, bits == 3, "quest completes with both addons");
            assert_eq!(achievement("skull_and_bones").await?, i64::from(bits == 3));
        }
    }
    assert_eq!(
        super::classic_quests_fixtures::progress(
            &owner,
            &admitted,
            &authority,
            &find("dread-lord")?.storage[1].track
        )
        .await?,
        1
    );
    // Buy a second Leader document. A fresh USE must refuse and retain it.
    mint_at(&owner, &admitted, 770, 1, &mut ordinal, at).await?;
    use_native(&owner, &mut admitted, 770, UseDisposition::Rejected).await?;
    assert_eq!(quantity(h, 770).await?, 1);
    mask(&owner, &admitted, outfit, 3).await?;
    assert_eq!(achievement("skull_and_bones").await?, 1);
    let grants: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_appearance_unlock_receipts WHERE source_kind='quest'",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(grants, 3);

    // Crystal actions_lever_brotherhood.lua:2-3,19-54. Visit both altars
    // as Dread Lord with a purchased small diamond for each independent claim.
    let levers = oteryn_gameplay_quests::quest::world_callbacks::load_for(lowered.catalogue())?;
    let mut player = Parent { owner, admitted };
    for (uid, output, approach) in [(3045, 768, 1_i16), (3046, 770, -1)] {
        let lever = levers
            .iter()
            .find(|row| row.quest == join.quest && row.selector.unique == Some(uid))
            .ok_or("Brotherhood lever")?;
        let source = lever.selector.native.as_ref().ok_or("native lever")?;
        let [diamond] = lever.offerings.as_slice() else {
            return Err("one diamond offering".into());
        };
        assert_eq!((&diamond.item, diamond.count), (&item_key(3028), 1));
        let altar = diamond.position;
        super::l6_native_signs_fixtures::relocate(
            &player.owner,
            player.admitted.runtime_actor.ok_or("actor")?,
            player.admitted.game_session_id,
            Position {
                y: altar
                    .y
                    .checked_add_signed(approach)
                    .ok_or("altar approach")?,
                ..altar
            },
        )
        .await?;
        input_item(
            &player.owner,
            fence.item_fence(),
            diamond,
            u64::from(uid),
            true,
        )
        .await?;
        player.drop_item(altar, 3028, 1).await?;
        player
            .use_item(source.position, source.appearance, None)
            .await?;
        assert_eq!(
            super::m07_dreamer_levers_fixtures::documents(h, altar, output).await?,
            1,
            "portable ground output for {uid}"
        );
        let [rank, claim] = lever.storage.as_slice() else {
            return Err("rank and claim".into());
        };
        for (guard, expected) in [(rank, 4), (claim, 1)] {
            assert_eq!(
                super::classic_quests_fixtures::progress(
                    &player.owner,
                    &player.admitted,
                    &authority,
                    &guard.track
                )
                .await?,
                expected
            );
        }
    }
    eprintln!(
        "Brotherhood verified original Follower, three appearance grants, completion, Dread Lord and rejected repeat"
    );
    Ok(())
}
const START: Position = pos(32861, 32240, 9);
// Crystal actions_walls.lua and actions_tic_tac_teleport.lua on the committed cells.
const WALL_EXIT: (i32, i32) = (32762, 32290);
const WALL_CONTROLS: [(u16, u16); 4] = [
    (32763, 32291),
    (32761, 32291),
    (32763, 32289),
    (32761, 32289),
];
// actions_tic_tac_teleport.lua: either lever of action 8033 lifts these pillars. They close the
// only way from the token hall to the exit, so the lever outside is the one a player pulls.
const BOARD_GATE: (std::ops::RangeInclusive<i32>, i32) = (32835..=32838, 32285);
const TOKENS: [(u16, u16, u16); 9] = [
    (32845, 32264, 3548),
    (32843, 32266, 3548),
    (32843, 32268, 3548),
    (32845, 32268, 3548),
    (32844, 32267, 3548),
    (32840, 32269, 3548),
    (32841, 32269, 3547),
    (32840, 32268, 3547),
    (32842, 32267, 3547),
];

const fn pos(x: u16, y: u16, z: i8) -> Position {
    Position { x, y, floor: -z }
}

struct Parent<'a, 'f, 's> {
    owner: ComposedFreshAdmission<'a, 'f, 's>,
    admitted: AdmittedSession,
}
impl Parent<'_, '_, '_> {
    async fn pillows(&self, control: u16) -> TestResult<[u16; 6]> {
        use crate::gameplay_transport::{item_ref_admission::pinned_index, loop_move::loop_ground};
        let map = self.owner.bundle_map().ok_or("colour room")?;
        let index = {
            let runtime = self.owner.runtime.lock().await;
            pinned_index(&runtime, self.owner.active_generation).ok_or("item index")?
        };
        let ground = loop_ground(&self.owner, map.overlay.base(), Some(index))
            .await
            .ok_or("pillow ground")?;
        let facts = ground.facts(&map.facts);
        let mut line = [0; 6];
        for (offset, appearance) in line.iter_mut().enumerate() {
            let offset = u16::try_from(offset)?;
            let (x, y) = if control < 6 {
                (32818 + offset, 32334 + control)
            } else {
                (32818 + control - 6, 32334 + offset)
            };
            let at = crate::map::overlay::TilePos { x, y, floor: -9 };
            let stack = crate::map::view::compose_tile(ground.overlay(), &facts, at)
                .map_err(debug)?
                .ok_or("board tile")?;
            let [_, pillow] = stack.entries.as_slice() else {
                return Err(format!("pillow stack at {at:?}").into());
            };
            *appearance = pillow.facts.appearance_id;
        }
        Ok(line)
    }

    async fn puzzles(&mut self, h: &Harness) -> TestResult {
        self.walk(pos(32861, 32239, 9), 0).await?;
        self.arrived(pos(32861, 32235, 9)).await?;
        self.use_item(dreamer_fire_bug::SOURCE, 3134, Some(2243))
            .await?;
        self.walk(dreamer_fire_bug::SOURCE, 0).await?;
        self.arrived(dreamer_fire_bug::DESTINATION).await?;
        self.drop_item(pos(32857, 32225, 11), 6299, 1).await?;
        self.walk(pos(32857, 32230, 11), 0).await?;
        self.arrived(pos(32819, 32347, 9)).await?;
        for (index, (control, count)) in COLOUR_MOVES.into_iter().enumerate() {
            let plate = if control < 6 {
                pos(32816, 32334 + control, 9)
            } else {
                pos(32818 + control - 6, 32332, 9)
            };
            let beside = pos(
                plate.x - u16::from(control < 6),
                plate.y - u16::from(control >= 6),
                9,
            );
            if index > 0 {
                // Every press is a real step; only the plain floor between two of the 124
                // switch changes is skipped, or the journey outlasts its time limit.
                super::l6_native_signs_fixtures::relocate(
                    &self.owner,
                    self.admitted.runtime_actor.ok_or("actor")?,
                    self.admitted.game_session_id,
                    beside,
                )
                .await?;
            }
            let mut before = self.pillows(control).await?;
            for _ in 0..count {
                // Crystal movement_riddle.lua rotates one row east or one column south.
                // A STEP can succeed while the atomic ground move rolls back. Press
                // once more only if the player can see the line did not move.
                let mut expected = before;
                expected.rotate_right(1);
                self.walk(plate, 0).await?;
                self.walk(beside, 0).await?;
                let mut after = self.pillows(control).await?;
                if after == before && after != expected {
                    self.walk(plate, 0).await?;
                    self.walk(beside, 0).await?;
                    after = self.pillows(control).await?;
                }
                assert_eq!(after, expected, "pillow control {control}");
                before = after;
            }
        }
        // A step whose scene commit misses its deadline changes nothing; step on again.
        let exit = pos(32826, 32347, 9);
        for _ in 0..3 {
            self.walk(exit, 0).await?;
            if self.current().await? != local(exit) {
                break;
            }
            self.walk(pos(32826, 32346, 9), 0).await?;
        }
        self.arrived(pos(32766, 32275, 14)).await?;
        self.walk(pos(32765, 32275, 14), 0).await?;
        // The cave ring leads to this teleport. The teleport at 32762,32280 stands inside the
        // walled room and only leads back out to the ring.
        self.walk(pos(32764, 32305, 14), 0).await?;
        self.arrived(pos(32762, 32289, 14)).await?;
        for (x, y) in WALL_CONTROLS {
            self.use_item(pos(x, y, 14), 2772, None).await?;
        }
        self.walk(pos(32762, 32290, 14), 0).await?;
        self.arrived(pos(32852, 32287, 14)).await?;
        self.dispense_tokens().await?;
        for (x, y, item) in TOKENS {
            self.drop_item(pos(x, y, 14), item, 1).await?;
        }
        self.use_item(pos(32836, 32278, 14), 2772, None).await?;
        // Cross the passage before the inner lever restores the pillars.
        self.walk(pos(32835, 32286, 14), 0).await?;
        self.use_item(pos(32834, 32285, 14), 2772, None).await?;
        self.use_item(pos(32834, 32285, 14), 2772, None).await?;
        self.walk(pos(32836, 32288, 14), 0).await?;
        super::dreamer_room_fixtures::dream_room!(self, h);
        for (source, destination) in [
            (pos(32920, 32297, 13), pos(32916, 32278, 14)),
            (pos(32915, 32278, 14), pos(32915, 32263, 14)),
            (pos(32916, 32263, 14), pos(32946, 32270, 13)),
            (pos(32953, 32277, 13), pos(32976, 32270, 14)),
            (pos(32976, 32271, 14), pos(32933, 32282, 13)),
            (pos(32933, 32269, 13), pos(32753, 32344, 14)),
        ] {
            self.walk(source, 0).await?;
            self.arrived(destination).await?;
        }
        self.walk(pos(32760, 32330, 14), 0).await?;
        self.arrived(pos(32844, 32238, 14)).await?;
        self.walk(pos(32840, 32226, 14), 0).await?;
        self.arrived(pos(32844, 32228, 14)).await?;
        Ok(())
    }
    fn tick(&mut self, duration: Duration) -> TestResult {
        self.owner.clock_origin = self
            .owner
            .clock_origin
            .checked_sub(duration)
            .ok_or("fixture clock")?;
        Ok(())
    }

    async fn current(&self) -> TestResult<MovementLocalPosition> {
        super::full_world_support::position(
            &self.owner,
            self.admitted.runtime_actor.ok_or("actor")?,
        )
        .await
    }

    async fn arrived(&self, expected: Position) -> TestResult {
        assert_eq!(self.current().await?, local(expected), "journey landing");
        Ok(())
    }

    async fn walk(&mut self, target: Position, reach: u16) -> TestResult {
        let current = self.current().await?;
        let cells = &self.owner.movement_cells;
        let map = self.owner.bundle_map().ok_or("world")?;
        let destination = local(target);
        if current.floor != destination.floor {
            return Err(format!("cannot approach {destination:?} from {current:?}").into());
        }
        let mut frontier = VecDeque::from([(current.x, current.y)]);
        let mut parents = BTreeMap::from([((current.x, current.y), None)]);
        let mut end = None;
        for _ in 0..4096 {
            let Some((x, y)) = frontier.pop_front() else {
                break;
            };
            if x.abs_diff(destination.x).max(y.abs_diff(destination.y)) <= u32::from(reach) {
                end = Some((x, y));
                break;
            }
            for direction in [
                StepDirection::North,
                StepDirection::East,
                StepDirection::South,
                StepDirection::West,
                StepDirection::NorthEast,
                StepDirection::SouthEast,
                StepDirection::SouthWest,
                StepDirection::NorthWest,
            ] {
                // The wall room's exit tile is its centre, so the levers are reached diagonally.
                if direction.is_diagonal()
                    && !(current.floor == 14
                        && x.abs_diff(WALL_EXIT.0).max(y.abs_diff(WALL_EXIT.1)) <= 1)
                {
                    continue;
                }
                let (dx, dy) = direction.delta();
                let next = (x + dx, y + dy);
                if parents.contains_key(&next)
                    || next
                        .0
                        .abs_diff(destination.x)
                        .max(next.1.abs_diff(destination.y))
                        > 80
                {
                    continue;
                }
                let cell = LogicalCell {
                    x: next.0,
                    y: next.1,
                    z: i32::from(current.floor),
                };
                // Travel between the colour controls without pressing another switch.
                // Approach offerings from a free neighbour, keeping the board intact.
                if current.floor == 14
                    && TOKENS
                        .iter()
                        .any(|&(x, y, _)| (i32::from(x), i32::from(y)) == next)
                {
                    continue;
                }
                let colour_switch = current.floor == 9
                    && ((next.0 == 32816 && (32334..=32339).contains(&next.1))
                        || (next.1 == 32332 && (32818..=32823).contains(&next.0)));
                // Crystal's movement_wall_teleport.lua sends an early step out of the wall room.
                let wall_exit = current.floor == 14 && next == WALL_EXIT;
                // The static cells keep the pillars; the live World says whether they are lifted.
                let lifted_gate = current.floor == 14
                    && next.1 == BOARD_GATE.1
                    && BOARD_GATE.0.contains(&next.0)
                    && !map.facts.quest_callback_blocked(
                        map.overlay.base(),
                        crate::map::overlay::TilePos {
                            x: u16::try_from(next.0)?,
                            y: u16::try_from(next.1)?,
                            floor: target.floor,
                        },
                        false,
                    );
                if !(lifted_gate
                    || matches!(
                        cells.index().lookup(cells.scope(), cell),
                        Ok(CollisionClass::Walkable)
                    ))
                    || (next != (destination.x, destination.y)
                        && (colour_switch
                            || wall_exit
                            || crate::map::floor::is_teleport(cells, cell)))
                {
                    continue;
                }
                parents.insert(next, Some(((x, y), direction)));
                frontier.push_back(next);
            }
        }
        let mut at =
            end.ok_or_else(|| format!("no production route from {current:?} to {target:?}"))?;
        let mut steps = Vec::new();
        while let Some(&(previous, direction)) = parents.get(&at).and_then(Option::as_ref) {
            steps.push(direction);
            at = previous;
        }
        for direction in steps.into_iter().rev() {
            self.tick(Duration::from_millis(450))?;
            let (outcome, _) = self
                .owner
                .paced_step(
                    self.admitted.runtime_actor.ok_or("actor")?,
                    self.admitted.game_session_id,
                    direction,
                )
                .await;
            assert_eq!(
                outcome.disposition,
                StepDisposition::Moved,
                "approaching {target:?}"
            );
            if direction.is_diagonal() {
                // A diagonal step costs three cardinal beats.
                self.tick(Duration::from_millis(900))?;
            }
        }
        Ok(())
    }

    async fn dispense_tokens(&mut self) -> TestResult {
        self.use_item(pos(32838, 32263, 14), 2772, Some(2272))
            .await?;
        // USE addresses the original placement, including after its first turn.
        self.use_item(pos(32838, 32263, 14), 2772, Some(2272))
            .await?;
        for (at, item, count) in [
            (pos(32838, 32264, 14), 3547, 8),
            (pos(32839, 32263, 14), 3548, 12),
        ] {
            self.walk(at, 1).await?;
            self.admitted = super::dreamer_board_fixtures::pickup(
                &self.owner,
                self.admitted,
                at,
                item_reference(&self.owner, item)?,
                count,
            )
            .await?;
        }
        Ok(())
    }

    async fn use_item(&mut self, at: Position, appearance: u16, uid: Option<u16>) -> TestResult {
        self.walk(at, 1).await?;
        let map = self.owner.bundle_map().ok_or("world")?;
        let base = map.overlay.base();
        let tile = base.tile(at.x, at.y, at.floor).ok_or("source tile")?;
        let ordinal = super::qc_pinned_world::ordinal(tile, appearance, uid)?;
        let key = oteryn_world_bundle::bundle::placement_key(at.floor, at.x, at.y, ordinal)
            .ok_or("source placement")?;
        let mut placement = base.digest().to_vec();
        placement.extend_from_slice(&key.to_be_bytes());
        let target = WorldObjectTarget {
            placement,
            expected_revision: map.facts.object_revision(key),
        };
        let payload = encode_use_intent(&target).map_err(debug)?;
        let command = self.admitted.continuity.next_command_id;
        self.tick(Duration::from_millis(250))?;
        let reply = wire(&self.owner, &mut self.admitted, command, 2, payload).await?;
        assert_eq!(
            decode_use_result(&reply).map_err(debug)?,
            UseDisposition::Committed,
            "USE {appearance} at {at:?}"
        );
        Ok(())
    }

    async fn drop_item(&mut self, at: Position, item: u16, count: u8) -> TestResult {
        if item != 6299 {
            self.walk(at, 1).await?;
        }
        let reference = item_reference(&self.owner, item)?;
        let (next, outcome, _) = super::map_seed_planting_fixtures::drop_exchange_at(
            &self.owner,
            self.admitted,
            self.admitted.continuity.next_command_id,
            None,
            reference,
            count,
            false,
            oteryn_protocol_oteryn::item_view::WorldTilePosition {
                x: i32::from(at.x),
                y: i32::from(at.y),
                floor: -i16::from(at.floor),
            },
        )
        .await?;
        self.admitted = next;
        assert_eq!(
            outcome,
            Some(oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Moved),
            "MOVE item {item} to {at:?}"
        );
        Ok(())
    }

    async fn pickup_essences(&mut self, at: Position) -> TestResult {
        use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
        use oteryn_protocol_oteryn::{
            ClientCommandValue, MessageType, decode_command_result, decode_snapshot_body,
            decode_snapshot_chunk_framing, decode_wire_envelope, encode_client_command,
            item_view::{
                COMMAND_TYPE_ITEM_MOVE_INTENT, ItemHandle, ItemMoveDestination, ItemMoveIntent,
                ItemMoveOutcome, ItemMoveSelection, decode_item_move_result_with_equip_drop,
                encode_item_move_intent_for,
            },
            world_map::{
                MapDefinition, MapOrigin, STATE_DOMAIN_WORLD_MAP_VIEW, decode_world_map_snapshot,
            },
        };
        use tokio::io::AsyncWriteExt;

        let item = item_reference(&self.owner, 6499)?;
        let admitted = self.admitted;
        let command = admitted.continuity.next_command_id;
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let serve = async {
            let end = serve_admitted(&mut server, admitted, &self.owner, IDLE_LIVENESS).await;
            drop(server);
            end
        };
        let peer = async {
            let mut snapshot = Vec::new();
            loop {
                let raw = super::item_look_fixtures::read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&raw).map_err(debug)?;
                match envelope.message_type() {
                    MessageType::SnapshotChunk => {
                        let (_, body) =
                            decode_snapshot_chunk_framing(envelope.payload()).map_err(debug)?;
                        snapshot.extend_from_slice(body);
                    }
                    MessageType::SnapshotCommit => break,
                    _ => continue,
                }
            }
            let domains = decode_snapshot_body(&snapshot).map_err(debug)?;
            let map = domains
                .iter()
                .find(|domain| domain.domain_id == STATE_DOMAIN_WORLD_MAP_VIEW)
                .ok_or("world map snapshot")?;
            let map = decode_world_map_snapshot(map.payload).map_err(debug)?;
            let cell = map
                .tiles
                .iter()
                .find(|cell| {
                    cell.position.x == i32::from(at.x)
                        && cell.position.y == i32::from(at.y)
                        && cell.position.floor == -i16::from(at.floor)
                })
                .ok_or("visible essence cell")?;
            let item = cell
                .items
                .iter()
                .find(|entry| entry.definition == MapDefinition::Item(item))
                .ok_or("visible essence stack")?;
            assert_eq!(item.count, 100);
            let MapOrigin::Handle(handle) = item.origin else {
                return Err("essence pickup handle".into());
            };
            let payload = encode_item_move_intent_for(
                &ItemMoveIntent {
                    source: ItemHandle::new(handle.get()).ok_or("essence item handle")?,
                    destination: ItemMoveDestination::MainBackpack,
                },
                ItemMoveSelection {
                    container_tree: true,
                    equip_drop: true,
                    ..Default::default()
                },
            )
            .map_err(debug)?;
            let frame = encode_client_command(
                admitted.continuity.connection_generation,
                &ClientCommandValue {
                    command_id: command,
                    command_type: COMMAND_TYPE_ITEM_MOVE_INTENT,
                    payload: &payload,
                },
            )
            .map_err(debug)?;
            client.write_u32(u32::try_from(frame.len())?).await?;
            client.write_all(&frame).await?;
            loop {
                let raw = super::item_look_fixtures::read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&raw).map_err(debug)?;
                if envelope.message_type() != MessageType::CommandResult {
                    continue;
                }
                let reply = decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(reply.command_id, command);
                assert_eq!(
                    decode_item_move_result_with_equip_drop(reply.payload, true).map_err(debug)?,
                    ItemMoveOutcome::Moved
                );
                client.shutdown().await?;
                return Ok::<_, Box<dyn std::error::Error>>(());
            }
        };
        let (end, outcome) = tokio::time::timeout(
            Duration::from_secs(30),
            super::fixture::join_two(serve, peer),
        )
        .await?;
        outcome?;
        let ConnectionEnd::AdmittedThenDisconnected(next) = end else {
            return Err(format!("essence MOVE disconnected unexpectedly: {end:?}").into());
        };
        self.admitted = next;
        Ok(())
    }
}
fn item_key(item: u16) -> String {
    format!("oteryn:item.tibia.i{item}")
}

fn item_reference(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    item: u16,
) -> TestResult<std::num::NonZeroU32> {
    owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", &item_key(item), "definition-r1"))
        .ok_or_else(|| format!("active item binding for {item}").into())
}

// Same legal B3 control sequence as dreamers_challenge_journey.
const COLOUR_MOVES: [(u16, u16); 124] = [
    (2, 4),
    (11, 5),
    (2, 2),
    (11, 1),
    (0, 5),
    (8, 1),
    (0, 1),
    (8, 5),
    (6, 3),
    (1, 2),
    (6, 3),
    (1, 4),
    (6, 3),
    (3, 3),
    (6, 3),
    (3, 3),
    (5, 3),
    (8, 2),
    (5, 3),
    (8, 4),
    (4, 5),
    (9, 3),
    (4, 1),
    (9, 3),
    (5, 3),
    (10, 2),
    (5, 3),
    (10, 4),
    (6, 3),
    (2, 4),
    (6, 3),
    (2, 2),
    (1, 2),
    (7, 1),
    (1, 4),
    (7, 5),
    (10, 4),
    (4, 3),
    (10, 2),
    (4, 3),
    (4, 2),
    (9, 5),
    (4, 4),
    (9, 1),
    (1, 5),
    (7, 5),
    (1, 1),
    (7, 1),
    (9, 4),
    (0, 4),
    (9, 2),
    (0, 2),
    (5, 1),
    (7, 1),
    (5, 5),
    (7, 5),
    (11, 2),
    (5, 2),
    (11, 4),
    (5, 4),
    (7, 1),
    (1, 5),
    (7, 5),
    (1, 1),
    (7, 5),
    (0, 1),
    (7, 1),
    (0, 5),
    (8, 2),
    (2, 2),
    (8, 4),
    (2, 4),
    (11, 5),
    (4, 2),
    (11, 1),
    (4, 4),
    (8, 1),
    (2, 1),
    (8, 5),
    (2, 5),
    (2, 2),
    (8, 2),
    (2, 4),
    (8, 4),
    (9, 1),
    (2, 4),
    (9, 5),
    (2, 2),
    (7, 4),
    (0, 5),
    (7, 2),
    (0, 1),
    (4, 5),
    (6, 1),
    (4, 1),
    (6, 5),
    (5, 4),
    (6, 2),
    (5, 2),
    (6, 4),
    (4, 4),
    (6, 1),
    (4, 2),
    (6, 5),
    (4, 5),
    (9, 5),
    (4, 1),
    (9, 1),
    (9, 1),
    (5, 5),
    (9, 5),
    (5, 1),
    (8, 5),
    (1, 1),
    (8, 1),
    (1, 5),
    (0, 2),
    (10, 1),
    (0, 4),
    (10, 5),
    (0, 1),
    (10, 1),
    (0, 5),
    (10, 5),
];
