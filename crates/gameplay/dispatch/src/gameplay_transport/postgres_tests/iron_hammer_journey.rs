//! Iron Hammer is a free, reward-only quest in the Kazordoon minotaur caves.
use std::{
    collections::{BTreeMap, VecDeque},
    num::NonZeroU64,
    sync::Arc,
    time::Duration,
};

use super::fixture::{Harness, debug};
use super::reward_journey_fixtures::{admit, assert_hidden_journal, object, reconnect};
use super::{ComposedFreshAdmission, Dependencies, TestResult};
use crate::content::{CollisionClass, LogicalCell};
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
use oteryn_protocol_oteryn::world_spatial::StepDirection;

const NAME: &str = "iron_hammer_full_journey";
const QUEST: &str = "oteryn:quest.iron_hammer_quest";
const CLAIM: &str = "oteryn:reward-claim.kv.ironhamer";
// The loose stone pile at the surface entrance to the minotaur caves.
const PILE: TilePos = TilePos {
    x: 32448,
    y: 31991,
    floor: -7,
};
const PILE_APPEARANCE: u16 = 593;
const SHOVEL: &str = "oteryn:item.tibia.i3457";

#[test]
fn iron_hammer_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, NAME, false, false).await?;
        eprintln!("POSTGRES_CASE_STARTED {NAME}");
        super::kill_reward_e2e_fixtures::scenario_thread::with_fixture(h, play).await
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

async fn play(h: &Harness) -> TestResult {
    let mut chests = super::quest_catalogue_chests_fixtures::cases()?
        .into_iter()
        .filter(|chest| chest.claim == CLAIM);
    let chest = chests.next().ok_or("Iron Hammer claim")?;
    assert!(chests.next().is_none());
    let (x, y, floor) = chest.position;
    let start = TilePos {
        x: PILE.x + 1,
        ..PILE
    };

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
    let world = super::source_world_crop::compiled_region(
        TilePos {
            x: x - 14,
            y: y - 3,
            floor,
        },
        TilePos {
            x: PILE.x + 8,
            y: PILE.y + 3,
            floor: PILE.floor,
        },
        start,
        native,
    )?;
    let target = object(
        &world,
        TilePos { x, y, floor },
        chest.appearance,
        Some(chest.unique),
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
    let journal_index = log
        .active()
        .quests()
        .iter()
        .position(|quest| quest.key == QUEST);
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
    let claims = async || -> TestResult<Vec<String>> {
        Ok(sqlx::query_scalar("SELECT claim_production_key FROM game_reward_claims WHERE character_id=$1::uuid ORDER BY claim_production_key LIMIT 2")
            .bind(crate::gameplay_transport::canonical_uuid(character.as_bytes()))
            .fetch_all(&h.pool).await?)
    };

    let before = backpack().await?;
    assert!(claims().await?.is_empty());
    let initial = h
        .root
        .read_character_quest_state(&authority, character)
        .await
        .map_err(debug)?;
    assert!(!initial.states().contains_key(QUEST));
    assert_hidden_journal(&owner, &mut admitted, journal_index).await?;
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
    assert_hidden_journal(&owner, &mut admitted, journal_index).await?;
    super::annihilator_route_fixtures::step(&mut owner, &mut admitted, StepDirection::West).await?;
    let landing = super::full_world_support::position(&owner, deps.actor).await?;
    assert_eq!(
        landing,
        MovementLocalPosition {
            x: i32::from(PILE.x),
            y: i32::from(PILE.y),
            floor: -i16::from(floor),
        }
    );

    let chest_position = MovementLocalPosition {
        x: i32::from(x),
        y: i32::from(y),
        floor: -i16::from(floor),
    };
    let route = cave_route(&owner, landing, chest_position)?;
    assert!(!route.is_empty());
    for direction in route {
        super::annihilator_route_fixtures::step(&mut owner, &mut admitted, direction).await?;
    }
    let approach = super::full_world_support::position(&owner, deps.actor).await?;
    assert_eq!(approach.floor, chest_position.floor);
    assert_eq!(
        crate::movement::path_search::chebyshev(approach, chest_position),
        1
    );
    assert_hidden_journal(&owner, &mut admitted, journal_index).await?;

    assert_eq!(
        super::annihilator_route_fixtures::use_target(&mut owner, &mut admitted, &target).await?,
        UseDisposition::Committed
    );
    let rewarded = backpack().await?;
    let mut added = rewarded
        .entries
        .iter()
        .filter(|entry| !before.entries.contains(entry));
    let hammer = &added.next().ok_or("hammer minted into backpack")?.item;
    assert_eq!(hammer.definition.production_key, chest.root);
    assert_eq!(hammer.quantity, chest.quantity);
    assert!(added.next().is_none());
    assert_eq!(rewarded.entries.len(), before.entries.len() + 1);
    assert_eq!(rewarded.backpack, before.backpack);
    assert_eq!(claims().await?, [CLAIM]);

    // The donor's per-character once claim is the completion marker for this reward-only quest.
    let complete = h
        .root
        .read_character_quest_state(&authority, character)
        .await
        .map_err(debug)?;
    assert_eq!(complete.states(), initial.states());
    assert_eq!(complete.tracks(), initial.tracks());
    assert_hidden_journal(&owner, &mut admitted, journal_index).await?;
    let actor = reconnect(&owner, &mut admitted, h).await?;
    assert_eq!(
        super::full_world_support::position(&owner, actor).await?,
        approach
    );
    let restored = h
        .root
        .read_character_quest_state(&authority, character)
        .await
        .map_err(debug)?;
    assert_eq!(restored.states().get(QUEST), complete.states().get(QUEST));
    assert_eq!(restored.tracks(), complete.tracks());
    assert_hidden_journal(&owner, &mut admitted, journal_index).await?;
    assert_eq!(backpack().await?, rewarded);
    assert_eq!(claims().await?, [CLAIM]);

    assert_eq!(
        super::annihilator_route_fixtures::use_target(&mut owner, &mut admitted, &target).await?,
        UseDisposition::NothingToUse
    );
    assert_eq!(backpack().await?, rewarded);
    assert_eq!(claims().await?, [CLAIM]);
    Ok(())
}

// The cave bends around a rock wall. Search each source cell once instead of
// applying the bounded combat-chase search to this longer, winding route.
fn cave_route(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    landing: MovementLocalPosition,
    chest: MovementLocalPosition,
) -> TestResult<Vec<StepDirection>> {
    let cells = owner.movement_cells();
    let origin = (landing.x, landing.y);
    let mut pending = VecDeque::from([origin]);
    let mut previous = BTreeMap::new();
    let directions = [
        ((0, -1), StepDirection::North),
        ((-1, 0), StepDirection::West),
        ((1, 0), StepDirection::East),
        ((0, 1), StepDirection::South),
    ];
    while let Some(at) = pending.pop_front() {
        if (at.0 - chest.x).abs() + (at.1 - chest.y).abs() == 1 {
            let mut path = Vec::new();
            let mut cursor = at;
            while cursor != origin {
                let &(prior, direction) = previous.get(&cursor).ok_or("cave route parent")?;
                path.push(direction);
                cursor = prior;
            }
            path.reverse();
            return Ok(path);
        }
        for ((dx, dy), direction) in directions {
            let next = (at.0 + dx, at.1 + dy);
            if next == origin || previous.contains_key(&next) {
                continue;
            }
            let tile = LogicalCell {
                x: next.0,
                y: next.1,
                z: i32::from(landing.floor),
            };
            if matches!(
                cells.index().lookup(cells.scope(), tile),
                Ok(CollisionClass::Walkable)
            ) {
                if previous.len() == 4_096 {
                    return Err("Iron Hammer cave path exceeded the search bound".into());
                }
                previous.insert(next, (at, direction));
                pending.push_back(next);
            }
        }
    }
    Err(format!(
        "no source route from the shovel landing to the Iron Hammer chest ({} reachable cells)",
        previous.len()
    )
    .into())
}
