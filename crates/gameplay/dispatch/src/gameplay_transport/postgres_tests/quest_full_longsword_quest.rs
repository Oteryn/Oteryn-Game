//! The retained locked door has no key action. Test both sides independently.
//! Never credit the surface character with loot from the separate cave fixture.
//! Crystal 201189f8 data-global/startup/tables/chest.lua:1712-1735.
use super::annihilator_route_fixtures::{refuse_distant_use, step, use_target};
use super::fixture::{Harness, debug};
use super::katana_quest_journey_fixtures::{tile, walk};
use super::quest_catalogue_chests_fixtures::cases_including;
use super::reward_journey_fixtures::{admit, object};
use super::{Dependencies, TestResult};
use std::{num::NonZeroU64, sync::Arc, time::Duration};

use crate::foundation::{ChannelContentPin, MovementLocalPosition};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::gameplay_transport::last_position::AdmissionPosition;
use crate::gameplay_transport::quest_log::QuestLogLines;
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state, log::loader::load_embedded_quest_log,
};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};

const NAME: &str = "longsword_entry_and_reward_slices";

const ENTRY: &str = "oteryn:quest-callback/m01b/longsword/s1/entry";
const PREFIX: &str = "oteryn:reward-claim.kv.longsword";
// Loose stone pile over the rope spot in region-z07-x127-y124.b3.
const PILE: TilePos = tile(32663, 31962, -7);
// region-z08-x127-y124.b3, the only south passage from the rope spot.
const DOOR: TilePos = tile(32657, 31965, -8);
const PILE_APPEARANCE: u16 = 593;
const SHOVEL: &str = "oteryn:item.tibia.i3457";

#[test]
fn longsword_entry_and_reward_slices() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin.clone(), NAME, false, false).await?;
        eprintln!("POSTGRES_CASE_STARTED {NAME}");
        super::kill_reward_e2e_fixtures::scenario_thread::with_fixture(h, async |h| {
            play(h, true).await
        })
        .await?;
        eprintln!("LONGSWORD_ENTRY_LOCKED");
        let cave =
            Harness::create_with_admission_seed(admin, "longsword_cave", false, false).await?;
        super::kill_reward_e2e_fixtures::scenario_thread::with_fixture(cave, async |h| {
            play(h, false).await
        })
        .await
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

async fn play(h: &Harness, surface: bool) -> TestResult {
    let entry = oteryn_gameplay_quests::quest::world_callbacks::embedded_callbacks()?
        .iter()
        .find(|row| row.key == ENTRY)
        .ok_or("Dusalk entry")?;
    let pos = entry.selector.position.ok_or("entry position")?;
    let start = if surface {
        tile(pos.x + 1, pos.y, pos.floor)
    } else {
        tile(DOOR.x, DOOR.y + 1, DOOR.floor)
    };
    let mut chests = cases_including(|key| key.starts_with(PREFIX))?;
    chests.retain(|row| row.claim.starts_with(PREFIX));
    chests.sort_by_key(|row| row.unique);
    assert_eq!(chests.len(), 3);
    assert!(chests.iter().all(|row| row.servable));

    let request = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &activation).await?;
    let generation = controller.active().ok_or("production generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;

    // The southern stair crosses into the next region before the return north.
    let world = super::source_world_crop::compiled_regions(
        tile(32638, 31958, -9),
        tile(32670, 32006, -7),
        start,
        native,
    )?;
    let pile = object(&world, PILE, PILE_APPEARANCE, None)?;
    let shovel = native
        .item_index()
        .and_then(|index| index.definition_ref("Item", SHOVEL, "definition-r1"))
        .ok_or("native shovel definition")?;

    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        activation.activation_sequence(),
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        activation.frame_binding().digest(),
        world.map_revision_digest(),
        (
            i32::from(start.x),
            i32::from(start.y),
            -i16::from(start.floor),
        ),
    );
    let deps = Dependencies::with_content(
        pin,
        activation.qualified_room().clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    let source = load_embedded_quest_state("content-1").map_err(debug)?;
    let log = load_embedded_quest_log(&source)?.content;
    owner.quest_catalogue = Some(Arc::new(source.catalogue().clone()));
    owner.quest_log_content = Some(QuestLogLines::new(log).ok_or("quest journal")?);

    let mut admitted = deps.admitted;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 15, 16, 18])
            .ok_or("journey capabilities")?;
    assert!(matches!(
        admit(&owner, &mut admitted, &request).await?,
        AdmissionPosition::FirstLogin
    ));
    let character = admitted
        .item_fence
        .ok_or("original item fence")?
        .character_id;
    let backpack = async || -> TestResult<_> {
        h.root
            .read_character_backpack(&authority, character)
            .await
            .map_err(debug)?
            .ok_or_else(|| "admission backpack".into())
    };

    let progress = async |entered: bool, count: usize| -> TestResult {
        let state = h
            .root
            .read_character_quest_state(&authority, character)
            .await
            .map_err(debug)?;
        assert_eq!(entry.storage.len(), 2);
        for write in &entry.storage {
            assert_eq!(
                state.tracks().get(&write.track).copied(),
                entered.then_some(1)
            );
        }
        let claims: Vec<String> = sqlx::query_scalar(
            "SELECT claim_production_key FROM game_reward_claims WHERE character_id=$1::uuid ORDER BY claim_production_key LIMIT 4")
            .bind(crate::gameplay_transport::canonical_uuid(character.as_bytes()))
            .fetch_all(&h.pool).await?;
        assert_eq!(
            claims,
            chests[..count]
                .iter()
                .map(|row| row.claim.as_str())
                .collect::<Vec<_>>()
        );
        for (i, chest) in chests.iter().enumerate() {
            let key = chest
                .claim
                .strip_prefix("oteryn:reward-claim.kv.")
                .ok_or("KV claim")?;
            let track = format!("oteryn:quest-progress/kv/{key}/claimed");
            assert_eq!(
                state.tracks().get(&track).copied(),
                (i < count).then_some(1)
            );
        }
        assert_eq!(
            state
                .states()
                .get(&entry.quest)
                .is_some_and(|row| row.completed),
            count == chests.len()
        );
        Ok(())
    };
    let before = backpack().await?;
    progress(false, 0).await?;
    if surface {
        step(&mut owner, &mut admitted, StepDirection::West).await?;
        progress(true, 0).await?;
        walk(
            &mut owner,
            &mut admitted,
            tile(PILE.x + 1, PILE.y, PILE.floor),
        )
        .await?;
        let dig = encode_item_use_intent(&UseIntent {
            target: UseTarget::Item(NonZeroU64::MIN),
            use_with_map_item: Some(MapUseTarget::Object(pile)),
            use_with: None,
            use_with_position: None,
        })
        .map_err(debug)?;
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(Duration::from_secs(2))
            .ok_or("clock")?;
        let (next, outcome, _) = super::rust_lottery_fixtures::exchange(
            &owner,
            admitted,
            admitted.continuity.next_command_id,
            &dig,
            Some(shovel),
            None,
        )
        .await?;
        admitted = next;
        assert_eq!(
            outcome,
            UseDisposition::Committed,
            "shovel opens the loose stone pile"
        );

        step(&mut owner, &mut admitted, StepDirection::West).await?;
        let landing = super::full_world_support::position(&owner, deps.actor).await?;
        assert_eq!(
            landing,
            MovementLocalPosition {
                x: i32::from(PILE.x),
                y: i32::from(PILE.y),
                floor: 1 - i16::from(PILE.floor),
            }
        );

        progress(true, 0).await?;

        walk(
            &mut owner,
            &mut admitted,
            tile(DOOR.x, DOOR.y - 1, DOOR.floor),
        )
        .await?;
        let door = object(&world, DOOR, 6251, None)?;
        assert!(!world.enterable(DOOR));
        assert_eq!(
            use_target(&mut owner, &mut admitted, &door).await?,
            UseDisposition::Locked
        );
        assert!(!world.enterable(DOOR));
        let approach = super::full_world_support::position(&owner, deps.actor).await?;
        super::explorer_brooch_journey_fixtures::step_expect(
            &mut owner,
            &mut admitted,
            StepDirection::South,
            StepDisposition::Blocked,
        )
        .await?;
        assert_eq!(
            super::full_world_support::position(&owner, deps.actor).await?,
            approach,
            "a refused crossing must leave the player north of the door"
        );
        progress(true, 0).await?;
        assert_eq!(backpack().await?, before);
        return Ok(());
    }

    // Fresh admission on the south side. No entry credit or claims are seeded.
    // The lower stair landing is one tile south of the upward stair (1947).
    walk(&mut owner, &mut admitted, tile(32648, 32004, -9)).await?;
    progress(false, 0).await?;
    for (i, chest) in chests.iter().enumerate() {
        let (x, y, floor) = chest.position;
        let target = object(
            &world,
            tile(x, y, floor),
            chest.appearance,
            Some(chest.unique),
        )?;
        if i == 0 {
            // Stand west of the big table, still two tiles from the box.
            walk(&mut owner, &mut admitted, tile(x - 1, y + 2, floor)).await?;
            refuse_distant_use(&mut owner, &admitted, &target).await?;
            progress(false, 0).await?;
            assert_eq!(backpack().await?, before);
        }
        walk(&mut owner, &mut admitted, tile(x, y + 1, floor)).await?;
        let prior = backpack().await?;
        assert_eq!(
            use_target(&mut owner, &mut admitted, &target).await?,
            UseDisposition::Committed
        );
        progress(false, i + 1).await?;
        let after = backpack().await?;
        assert_eq!(after.entries.len(), prior.entries.len() + 1);
        let mut added = after
            .entries
            .iter()
            .filter(|row| !prior.entries.contains(row));
        let root = &added.next().ok_or("new reward")?.item;
        assert!(added.next().is_none());
        assert_eq!(root.definition.production_key, chest.root);
        assert_eq!(root.quantity, chest.quantity);
        let children: Vec<(String,i64,i32)> = sqlx::query_as(
            "SELECT i.definition_production_key,i.quantity,COALESCE(k.key_number,0)
             FROM game_item_nested_entries e JOIN game_item_instances i USING(item_instance_id)
             LEFT JOIN game_item_keys k USING(item_instance_id)
             WHERE e.parent_item_instance_id=encode($1,'hex')::uuid ORDER BY e.placement_ordinal LIMIT 5")
            .bind(root.item_instance_id.as_slice()).fetch_all(&h.pool).await?;
        assert_eq!(children, chest.contents);
        assert_eq!(
            use_target(&mut owner, &mut admitted, &target).await?,
            UseDisposition::NothingToUse
        );
        assert_eq!(backpack().await?, after);
        progress(false, i + 1).await?;
    }
    Ok(())
}
