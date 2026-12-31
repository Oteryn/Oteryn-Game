//! Nargor access is prepared. Only travel between encounters is shortened.
//! The scream must stay petrified until the player protects their ears.
use super::classic_quest_native_fixtures::use_object;
use super::explorer_society_journey_fixtures::relocate;
use super::fixture::{Harness, debug, id};
use super::quest_world_callbacks_fixtures::{callback, local};
use super::questpc8_authored_programmes_fixtures::step;
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAuthority, UseCommand,
};
use crate::gameplay_transport::item_view::{ItemKey, SessionItemView, inventory_from_backpack};
use crate::gameplay_transport::quest_callbacks::temporary_portal::CARRIED_PORTALS;
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state, reward_callbacks, world_callbacks::Position,
};
use oteryn_protocol_oteryn::world_object::{MapUseTarget, UseDisposition, UseIntent, UseTarget};
use oteryn_protocol_oteryn::world_spatial::StepDirection::{East, North, West};
use std::{sync::Arc, time::Instant};

const NAME: &str = "the_cursed_crystal_to_protected_ears";

#[test]
fn the_cursed_crystal_to_protected_ears() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            super::fixture::run(async |admin| {
                let h = Harness::create_with_admission_seed(admin, NAME, false, false).await?;
                let result = journey(&h).await;
                h.cleanup().await?;
                result
            })
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

fn tile(p: Position) -> TilePos {
    TilePos {
        x: p.x,
        y: p.y,
        floor: p.floor,
    }
}

fn contact(npc: &str) -> TestResult<Position> {
    let data: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/world/npc-placements/placements-00500-00999.json"
    )))?;
    let cell = &data["records"]
        .as_array()
        .ok_or("placements")?
        .iter()
        .find(|r| r["declaration"]["npc"] == npc)
        .ok_or("Joe placement")?["declaration"]["cell"];
    let mut p: Position = serde_json::from_value(cell.clone())?;
    p.floor = -p.floor;
    Ok(p)
}

async fn journey(h: &Harness) -> TestResult {
    let callbacks = reward_callbacks::load()?;
    let mission = callbacks
        .iter()
        .find(|c| c.key.ends_with("/cursed-crystal-start"))
        .ok_or("Joe mission")?;
    let joe = contact(&mission.npc)?;
    let start = Position {
        x: joe.x - 1,
        ..joe
    };
    let portal = &CARRIED_PORTALS[0];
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
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let world = super::source_world_crop::compiled_regions(
        TilePos {
            x: portal.portal.min.x,
            ..tile(start)
        },
        tile(start),
        tile(start),
        native,
    )?;
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let at = local(start);
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        activation.frame_binding().digest(),
        world.map_revision_digest(),
        (at.x, at.y, at.floor),
    );
    let deps = Dependencies::with_content(
        pin,
        activation.qualified_room().clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let mut admitted = deps.admitted;
    let session = admitted.game_session_id;
    deps.runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &activation).await?;
    let premium = super::qengine_endgame_stories_fixtures::current_premium(h).await?;
    let mut owner = deps.owner(h, &authority);
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), session);
    assert!(owner.session_premium_gate(session).await.premium_current());
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(
        load_embedded_quest_state("content-1")
            .map_err(debug)?
            .catalogue()
            .clone(),
    ));
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("fence")?;
    deps.bind_lease(fence.item_fence()).await?;
    admitted.runtime_actor = Some(deps.actor);
    admitted.item_fence = Some(fence.item_fence());
    admitted.first_entry = FirstEntryOutcome::Positioned;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            request.operation(),
        )
        .await
        .map_err(debug)?;
    super::item_look_fixtures::seed_main_backpack(
        h,
        &[
            ("oteryn:item.tibia.i16122", 1),
            ("oteryn:item.tibia.i11466", 1),
            ("oteryn:item.tibia.i9106", 1),
            ("oteryn:item.tibia.i10420", 1),
        ],
    )
    .await?;
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[4, 6, 11, 15, 18],
        )
        .ok_or("USE capabilities")?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;
    let [npc] =
        super::classic_quests_fixtures::install_positions(&owner, &admitted, [&mission.npc], [joe])
            .await?;
    for (command, word) in (100..).zip(["hi", "crystals", "cursed", "yes", "yes"]) {
        let lines =
            super::classic_quests_fixtures::talk(&mut owner, &admitted, npc, command, word).await?;
        assert!(!lines.is_empty(), "{word}");
    }
    for change in &mission.storage {
        check(h, &change.track, change.set).await?;
    }
    eprintln!("POSTGRES_JOE_ACCEPTED");
    play(&mut owner, &mut admitted, h).await
}

async fn check(h: &Harness, track: &str, expected: i64) -> TestResult {
    let value: i64 =
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(track)
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(value, expected, "{track}");
    Ok(())
}

use super::m39_bone_journey_fixtures::carried;
use oteryn_protocol_oteryn::world_spatial::StepDirection;

async fn approach(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    at: Position,
) -> TestResult<StepDirection> {
    use crate::content::{CollisionClass, LogicalCell};
    let cells = &owner.movement_cells;
    for (dx, dy, dir) in [
        (-1, 0, East),
        (1, 0, West),
        (0, 1, North),
        (0, -1, StepDirection::South),
    ] {
        let p = Position {
            x: at.x.checked_add_signed(dx).ok_or("x")?,
            y: at.y.checked_add_signed(dy).ok_or("y")?,
            ..at
        };
        let pos = local(p);
        if cells.index().lookup(
            cells.scope(),
            LogicalCell {
                x: pos.x,
                y: pos.y,
                z: i32::from(pos.floor),
            },
        ) == Ok(CollisionClass::Walkable)
        {
            relocate(owner, admitted, p).await?;
            return Ok(dir);
        }
    }
    Err(format!("no approach to {at:?}").into())
}

async fn enter(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    key: &str,
) -> TestResult {
    let c = callback(key)?;
    let at = c.selector.position.ok_or("step")?;
    let direction = approach(owner, a, at).await?;
    step(owner, a, a.continuity.next_command_id, direction).await?;
    assert_eq!(
        super::full_world_support::position(owner, a.runtime_actor.ok_or("actor")?).await?,
        local(c.teleport.unwrap_or(at)),
        "{key}"
    );
    Ok(())
}

async fn collect(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
    key: &str,
    item: u32,
) -> TestResult {
    let c = callback(key)?;
    let at = c.selector.position.ok_or("use")?;
    let ordinal = c.selector.native.as_ref().ok_or("binding")?.ordinal;
    approach(owner, a, at).await?;
    assert_eq!(carried(h, item).await?, 0);
    assert_eq!(
        use_object(owner, a, at, ordinal).await?,
        UseDisposition::Committed,
        "{key}"
    );
    for change in &c.storage {
        if !change.preserve {
            check(h, &change.track, change.set).await?;
        }
    }
    assert_eq!(carried(h, item).await?, 1, "{key}");
    if key.ends_with("/bell") {
        assert_eq!(
            use_object(owner, a, at, ordinal).await?,
            UseDisposition::Rejected
        );
        assert_eq!(carried(h, item).await?, 1);
    }
    Ok(())
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let shrine = callback("cursed-crystal/inscription")?;
    let line = &shrine.storage[0].track;
    let blood = callback("cursed-crystal/blood")?;
    let joe = &blood.storage[0].track;
    check(h, line, 0).await?;
    check(h, joe, 0).await?;
    collect(owner, a, h, "qready1-cursed-grind", 21507).await?;
    assert_eq!(carried(h, 16122).await?, 0);
    // No bell yet. The optional paper is deliberately skipped (Fandom, Method).
    let at = blood.selector.position.ok_or("blood")?;
    approach(owner, a, at).await?;
    assert_eq!(
        use_object(
            owner,
            a,
            at,
            blood.selector.native.as_ref().ok_or("crystal")?.ordinal
        )
        .await?,
        UseDisposition::Rejected
    );
    assert_eq!(carried(h, 21504).await?, 0);
    check(h, joe, 0).await?;
    collect(owner, a, h, "cursed-crystal/bell", 21554).await?;
    enter(owner, a, "crystal-stairs-33").await?;
    enter(owner, a, "cursed-crystal/inscription").await?;
    check(h, line, 1).await?;
    collect(owner, a, h, "cursed-crystal/blood", 21504).await?;
    check(h, joe, 1).await?;
    for (id, used, target, output) in [(110, 11466, 21504, 21505), (111, 21505, 21507, 21506)] {
        assert_eq!(
            combine(owner, a, id, used, target).await?,
            Some(UseDisposition::Committed)
        );
        assert_eq!(carried(h, used).await?, 0);
        assert_eq!(carried(h, target).await?, 0);
        assert_eq!(carried(h, output).await?, 1);
    }
    check(h, line, 2).await?;
    enter(owner, a, "crystal-stairs-35").await?;
    let rule = &CARRIED_PORTALS[0];
    let dest = rule.portal.destination;
    let lake = Position {
        x: dest.x,
        y: dest.y - 1,
        floor: rule.portal.min.floor,
    };
    relocate(owner, a, lake).await?;
    let actor = a.runtime_actor.ok_or("actor")?;
    let index = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|n| n.item_index())
        .ok_or("item index")?;
    let bell = index
        .definition_ref("Item", rule.item, "definition-r1")
        .ok_or("bell")?;
    let command = UseCommand {
        game_session_id: a.game_session_id,
        command_id: 112,
        item_fence: a.item_fence,
    };
    assert_eq!(
        owner
            .use_item_by_definition(actor, command, bell)
            .await
            .disposition,
        UseDisposition::Committed
    );
    for direction in [West, East] {
        step(owner, a, a.continuity.next_command_id, direction).await?;
    }
    assert_eq!(
        super::full_world_support::position(owner, actor).await?,
        local(Position {
            x: dest.x,
            y: dest.y,
            floor: dest.floor
        })
    );
    assert_eq!(carried(h, 21554).await?, 1);
    let wax = reward_callbacks::load()?
        .into_iter()
        .find(|c| c.key.ends_with("/cursed-crystal/protect-ears"))
        .ok_or("wax")?;
    let area = wax.self_target.ok_or("wax range")?;
    let pillar = Position {
        x: u16::midpoint(area.minimum.x, area.maximum.x),
        y: u16::midpoint(area.minimum.y, area.maximum.y),
        floor: area.minimum.floor,
    };
    approach(owner, a, pillar).await?;
    assert_ne!(
        combine(owner, a, 113, 21506, 10420).await?,
        Some(UseDisposition::Committed)
    );
    for item in [21506, 10420] {
        assert_eq!(carried(h, item).await?, 1);
    }
    let generation = owner
        .runtime
        .lock()
        .await
        .visible_entities()
        .players
        .iter()
        .find(|p| p.actor == actor)
        .ok_or("player")?
        .generation;
    let payload = oteryn_protocol_oteryn::world_object::encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with: Some(oteryn_protocol_oteryn::world_spatial_entities::EntityRef {
            identity: actor.placement_identity(),
            generation,
        }),
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    let reference = index
        .definition_ref(
            "Item",
            wax.carried_item.as_deref().ok_or("wax item")?,
            "definition-r1",
        )
        .ok_or("wax reference")?;
    let (next, result, _) = super::rust_lottery_fixtures::exchange_latest_source(
        owner,
        *a,
        a.continuity.next_command_id,
        &payload,
        Some(reference),
    )
    .await?;
    *a = next;
    assert_eq!(result, UseDisposition::Committed);
    check(h, joe, 2).await?;
    check(h, line, 2).await?;
    assert_eq!(
        combine(owner, a, 114, 21506, 10420).await?,
        Some(UseDisposition::Committed)
    );
    for item in [21506, 10420] {
        assert_eq!(carried(h, item).await?, 0);
    }
    check(h, joe, 3).await?;
    check(h, line, 3).await?;
    Ok(())
}

async fn combine(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    id: u64,
    source: u32,
    target: u32,
) -> TestResult<Option<UseDisposition>> {
    let fence = admitted.item_fence.ok_or("recipe fence")?;
    let inventory = owner
        .root
        .read_item_use_inventory(owner.character, owner.holder, fence)
        .await
        .map_err(debug)?;
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native recipes")?;
    let index = native.item_index().ok_or("native item index")?;
    let mut view = SessionItemView::resume(Default::default());
    view.snapshot(
        inventory_from_backpack(inventory.backpack.as_ref(), |definition| {
            index.definition_ref(
                &definition.family,
                &definition.production_key,
                &definition.revision_ref,
            )
        })
        .ok_or("recipe inventory")?,
        None,
    )
    .map_err(debug)?;
    let bag = inventory.backpack.as_ref().ok_or("recipe backpack")?;
    let operand = |key: &str| -> TestResult<_> {
        let item = bag
            .entries
            .iter()
            .find(|entry| entry.item.definition.production_key == key)
            .ok_or("selected operand")?;
        view.table()
            .handle(&ItemKey::Instance(item.item.item_instance_id))
            .ok_or_else(|| "selected operand handle".into())
    };
    let intent = UseIntent {
        target: UseTarget::Item(operand(&format!("oteryn:item.tibia.i{source}"))?),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Item(operand(&format!(
            "oteryn:item.tibia.i{target}"
        ))?)),
        use_with_position: None,
    };
    let command = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: id,
        item_fence: Some(fence),
    };
    Ok(crate::gameplay_transport::item_craft::dispatch(
        owner,
        admitted.runtime_actor.ok_or("actor")?,
        command,
        intent,
        Some(&view),
    )
    .await
    .map(|r| r.disposition))
}
