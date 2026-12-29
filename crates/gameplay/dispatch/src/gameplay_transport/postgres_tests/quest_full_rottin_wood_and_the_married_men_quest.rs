//! Crystal 201189f8 rottin_wood.lua and Fandom's quest spoiler. Buy marketable
//! Rabbit's Feet, wooden spoons, wool and a hammer. Travel and advance scene deadlines.
//! Journal stages follow Crystal 201189f8 data-global/lib/core/quests.lua:7297-7369.
//! Mission 2 and the fake recipe follow https://tibia.fandom.com/wiki/Rottin_Wood_and_the_Married_Men_Quest/Spoiler
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult,
    classic_quests_fixtures::{install_positions, talk, talk_expecting, travel},
    fixture::{Harness, debug, id, run},
    l6_world_pickups_fixtures::{NativeCrop, native_scene_with_appearances},
    prepare_current_session,
    quest_world_callbacks_fixtures::{callback, local},
    rottin_rewards_fixtures::{experience, source_reply},
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAuthority, UseCommand,
};
use crate::gameplay_transport::item_view::{ItemKey, SessionItemView, inventory_from_backpack};
use crate::map::{
    overlay::TilePos,
    view::{EntrySource, MapFacts},
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{
    classic_talk::{ROTTIN, ROTTIN_STATE, ROTTIN_WALLCOUNT},
    world_callbacks::{Callback, Position},
};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget,
};
use std::time::{Duration, Instant};

const NAME: &str = "rottin_wood_journey";
const FOOT: &str = "oteryn:item.tibia.i12172";
const RIBBON: &str = "oteryn:item.tibia.i12171";
const CHARM: &str = "oteryn:item.tibia.i12173";
const SPOON: &str = "oteryn:item.tibia.i3470";
const TIED_SPOON: &str = "oteryn:item.tibia.i12175";
const WOOL: &str = "oteryn:item.tibia.i10319";
const FAKE: &str = "oteryn:item.tibia.i12174";
const PLATINUM: &str = "oteryn:item.tibia.i3035";
const NET: &str = "oteryn:item.tibia.i12186";
const HAMMER: &str = "oteryn:item.tibia.i3460";

#[test]
fn rottin_wood_full_journey() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            scenario(false)?;
            scenario(true)
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn scenario(fake: bool) -> TestResult {
    run(async move |admin| {
        let h = Harness::create_quest_reward(admin, NAME, false).await?;
        let mut supplies = vec![(HAMMER, 1), (FOOT, if fake { 7 } else { 14 })];
        if fake {
            supplies.extend([(SPOON, 1); 7]);
            supplies.push((WOOL, 7));
        }
        super::item_look_fixtures::seed_main_backpack(&h, &supplies).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        let active = controller.active().ok_or("active")?;
        deps.room = pin.qualified_room().clone();
        let wall = callback("rottin-repair-42501")?;
        let target = wall.selector.position.ok_or("wall")?;
        let placement =
            super::npc_placement_fixtures::published(ROTTIN)?.ok_or("published Rottin Wood")?;
        let mut house: Position = serde_json::from_value(placement["cell"].clone())?;
        house.floor = -house.floor;
        let start = Position {
            y: house.y + 1,
            ..house
        };
        let beside_wall = Position {
            y: target.y + 1,
            ..target
        };
        let start_pos = local(start);
        let wave = callback("rottin-wood/final-net")?;
        let room = wave.effects.encounter.as_ref().ok_or("clearing")?;
        let hide = wave.teleport.ok_or("hideout")?;
        let crop = |bounds| NativeCrop {
            bytes: include_bytes!(
                "../../../../../../content/world/placements/region-z07-x127-y125.b3"
            ),
            region: (7, 127, 125),
            bounds,
            start: (start.x, start.y),
            expected: vec![],
        };
        let native = active.native_gameplay().ok_or("native content")?;
        let world = native_scene_with_appearances(
            native,
            vec![
                crop((house.x - 1, house.y - 1, house.x + 2, house.y + 2)),
                crop((target.x - 1, target.y, target.x + 1, beside_wall.y + 1)),
                crop((
                    room.room_min.x,
                    room.room_min.y,
                    room.room_max.x + 1,
                    hide.y + 1,
                )),
            ],
            &[],
            &[
                wall.effects.transform.ok_or("wall transform")?,
                12187,
                12189,
                3682,
            ],
        )?;
        let cells = world
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let combat_room = deps
            .room
            .bundle_view(
                cells.clone(),
                pin.frame_binding().digest(),
                world.map_revision_digest(),
                crate::content::NativeEntryStart {
                    x: start_pos.x,
                    y: start_pos.y,
                    floor: start_pos.floor,
                },
            )
            .ok_or("camp room")?;
        let channel_pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            active.identity().server_artifact_digest(),
            active.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            world.map_revision_digest(),
            (start_pos.x, start_pos.y, start_pos.floor),
        );
        super::e2e_mkt_rows::record_activation(&h, &channel_pin).await?;
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            16,
            channel_pin,
        )
        .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(deps.admitted.game_session_id)
                .await?
                .0;
        runtime
            .bind_attacker_lease(
                deps.actor,
                deps.admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
        runtime
            .initialize_pinned_test_position(deps.actor, start_pos)
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        let shipped = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
            .map_err(debug)?;
        let log = oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&shipped)?;
        let journal = log
            .content
            .active()
            .quests()
            .iter()
            .find(|row| row.key == oteryn_gameplay_quests::quest::rottin_walls::QUEST)
            .ok_or("Rottin Wood journal")?;
        assert_eq!(
            journal.missions[1].name,
            "Mission 2: In a State of Disrepair"
        );
        owner.quest_catalogue = Some(std::sync::Arc::new(shipped.catalogue().clone()));
        owner.movement_cells = (&cells).into();
        owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&combat_room));
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.continuity.selected_capabilities =
            crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                owner.offered_capabilities(),
                &[4, 6, 13],
            )
            .ok_or("quest session capabilities")?;
        owner.admit_progression_session(&mut admitted).await;
        deps.initialize(&owner).await;
        owner.admit_quest_session(&admitted).await;
        native
            .install_companion_policies(&mut *owner.runtime.lock().await)
            .map_err(debug)?;
        let [npc] = install_positions(&owner, &admitted, [ROTTIN], [house]).await?;
        let xp = experience(&h).await?;
        for (cmd, text) in (1..).zip(["hi", "mission", "yes", "yes"]) {
            talk(&mut owner, &admitted, npc, cmd, text).await?;
        }
        stage(&h, "mission01", 1, 1).await?;
        assert_eq!(quantity(&h, RIBBON).await?, 7);
        talk(&mut owner, &admitted, npc, 5, "mission").await?;
        talk_expecting(
            &mut owner,
            &admitted,
            npc,
            6,
            "yes",
            NpcIntentDisposition::Rejected,
        )
        .await?;
        stage(&h, "mission01", 1, 1).await?;
        payout(&h, xp, 0).await?;
        craft(&owner, admitted, &h, 10, [RIBBON, FOOT, CHARM]).await?;
        talk(&mut owner, &admitted, npc, 20, "mission").await?;
        assert_eq!(
            talk(&mut owner, &admitted, npc, 21, "yes").await?,
            source_reply("line-163")?
        );
        stage(&h, "mission01", 2, 2).await?;
        assert_eq!(quantity(&h, CHARM).await?, 0);
        payout(&h, xp + 100, 5).await?;

        talk(&mut owner, &admitted, npc, 22, "mission").await?;
        talk(&mut owner, &admitted, npc, 23, "yes").await?;
        stage(&h, "mission02", 1, 3).await?;
        travel(&owner, &admitted, beside_wall).await?;
        repair(&mut owner, admitted, &h, &wall, 30).await?;
        travel(&owner, &admitted, start).await?;
        for (cmd, text) in (40..).zip(["hi", "mission", "yes"]) {
            talk(&mut owner, &admitted, npc, cmd, text).await?;
        }
        stage(&h, "mission02", 2, 4).await?;
        payout(&h, xp + 600, 10).await?;

        for (cmd, text) in (50..).zip(["mission", "yes", "yes"]) {
            talk(&mut owner, &admitted, npc, cmd, text).await?;
        }
        stage(&h, "mission03", 1, 5).await?;
        assert!(!completed(&h).await?);
        assert_eq!(quantity(&h, NET).await?, 5);
        talk_expecting(
            &mut owner,
            &admitted,
            npc,
            53,
            "mission",
            NpcIntentDisposition::Rejected,
        )
        .await?;
        merchants(&mut owner, admitted, &h, &wave).await?;
        travel(&owner, &admitted, start).await?;
        owner
            .refresh_quest_session(admitted.game_session_id, false)
            .await;
        talk(&mut owner, &admitted, npc, 80, "hi").await?;
        assert_eq!(
            talk(&mut owner, &admitted, npc, 81, "mission").await?,
            source_reply("line-119")?
        );
        stage(&h, "mission03", 2, 6).await?;
        assert!(completed(&h).await?);
        payout(&h, xp + 1600, 20).await?;
        assert_eq!(
            talk(&mut owner, &admitted, npc, 82, "mission").await?,
            source_reply("line-141")?
        );
        payout(&h, xp + 1600, 20).await?;
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/merry_adventures'"
        ).fetch_one(&h.pool).await?;
        assert_eq!(count, 1);

        for (cmd, text) in (90..).zip(["task", "lucky charms", "yes"]) {
            talk(&mut owner, &admitted, npc, cmd, text).await?;
        }
        stage(&h, "task01", 1, 6).await?;
        if fake {
            craft(&owner, admitted, &h, 93, [RIBBON, SPOON, TIED_SPOON]).await?;
            craft(&owner, admitted, &h, 100, [TIED_SPOON, WOOL, FAKE]).await?;
        } else {
            craft(&owner, admitted, &h, 100, [RIBBON, FOOT, CHARM]).await?;
        }
        for (cmd, text) in (110..).zip(["task", "lucky charms", "yes"]) {
            talk(&mut owner, &admitted, npc, cmd, text).await?;
        }
        stage(&h, "task01", 2, 6).await?;
        assert_eq!(quantity(&h, CHARM).await?, 0);
        let coins = quantity(&h, PLATINUM).await?;
        let ring = quantity(&h, "oteryn:item.tibia.i3053").await?;
        let horn = quantity(&h, "oteryn:item.tibia.i12260").await?;
        assert_eq!(quantity(&h, FAKE).await?, 0);
        let bundle = if fake {
            (3, 0, 0)
        } else {
            let draw: i32 = sqlx::query_scalar(
                "SELECT (plan->>'reward_percentile')::integer FROM game_quest_reward_sources
             WHERE transition_key='oteryn:quest-reward/rottin-wood/lucky-loop'",
            )
            .fetch_one(&h.pool)
            .await?;
            match draw {
                0..=89 => (5, 0, 0),
                90..=98 => (3, 1, 0),
                99 => (0, 0, 1),
                _ => return Err("invalid Lucky Loop percentile".into()),
            }
        };
        assert_eq!((coins - 20, ring, horn), bundle);
        let bunny:bool=sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM game_account_achievements WHERE achievement_key='oteryn:achievement/bunny_slipped')"
        ).fetch_one(&h.pool).await?;
        assert_eq!(bunny, fake);
        assert!(track(&h, "oteryn:quest-progress/crystalserver/kv/lucky-loop-task").await? > 0);
        assert_eq!(experience(&h).await?, xp + 1700);
        for (cmd, text) in (120..).zip(["task", "repairs", "yes"]) {
            talk(&mut owner, &admitted, npc, cmd, text).await?;
        }
        stage(&h, "task02", 1, 6).await?;
        travel(&owner, &admitted, beside_wall).await?;
        repair(&mut owner, admitted, &h, &wall, 130).await?;
        travel(&owner, &admitted, start).await?;
        for (cmd, text) in (140..).zip(["hi", "task", "repairs", "yes"]) {
            talk(&mut owner, &admitted, npc, cmd, text).await?;
        }
        stage(&h, "task02", 2, 6).await?;
        assert!(completed(&h).await?);
        assert!(track(&h, "oteryn:quest-progress/crystalserver/kv/handyman-task").await? > 0);
        payout(&h, xp + 2200, coins + 5).await?;
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn completed(h: &Harness) -> TestResult<bool> {
    Ok(sqlx::query_scalar(
        "SELECT completed_character_revision IS NOT NULL
         FROM game_character_quest_states WHERE quest_key=$1",
    )
    .bind(oteryn_gameplay_quests::quest::rottin_walls::QUEST)
    .fetch_one(&h.pool)
    .await?)
}

async fn quantity(h: &Harness, key: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT COALESCE(sum(quantity),0)::bigint FROM game_item_instances
         WHERE definition_production_key=$1 AND lifecycle=1",
    )
    .bind(key)
    .fetch_one(&h.pool)
    .await?)
}

async fn track(h: &Harness, key: &str) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(key)
            .fetch_one(&h.pool)
            .await?,
    )
}

async fn stage(h: &Harness, name: &str, value: i64, line: i64) -> TestResult {
    assert_eq!(
        track(h, &format!("{ROTTIN_STATE}{name}")).await?,
        value,
        "{name}"
    );
    assert_eq!(track(h, &format!("{ROTTIN_STATE}questline")).await?, line);
    Ok(())
}

async fn payout(h: &Harness, xp: i64, coins: i64) -> TestResult {
    assert_eq!(experience(h).await?, xp);
    assert_eq!(quantity(h, PLATINUM).await?, coins);
    Ok(())
}

async fn craft(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    h: &Harness,
    first: u64,
    [source, target, product]: [&str; 3],
) -> TestResult {
    let targets = quantity(h, target).await?;
    assert_eq!(quantity(h, source).await?, 7);
    for command in first..first + 7 {
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "quest fence")?
            .ok_or("quest fence")?
            .item_fence();
        let inventory = owner
            .root
            .read_item_use_inventory(owner.character, owner.holder, fence)
            .await
            .map_err(debug)?;
        let backpack = inventory.backpack.as_ref().ok_or("recipe backpack")?;
        let native_index = owner
            .active_generation
            .and_then(|generation| generation.native_gameplay())
            .and_then(|native| native.item_index())
            .ok_or("production item index")?;
        let mut view = SessionItemView::resume(Default::default());
        view.snapshot(
            inventory_from_backpack(Some(backpack), |definition| {
                native_index.definition_ref(
                    &definition.family,
                    &definition.production_key,
                    &definition.revision_ref,
                )
            })
            .ok_or("recipe inventory")?,
            None,
        )
        .map_err(debug)?;
        let operand = |key| -> TestResult<_> {
            let item = &backpack
                .entries
                .iter()
                .find(|entry| entry.item.definition.production_key == key)
                .ok_or("recipe operand")?
                .item;
            let instance = item.item_instance_id;
            let handle = view
                .table()
                .handle(&ItemKey::Instance(instance))
                .ok_or("recipe operand handle")?;
            Ok(handle)
        };
        let actor = admitted.runtime_actor.ok_or("actor")?;
        let used = crate::gameplay_transport::mining::dispatch_map_use(
            owner,
            actor,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: command,
                item_fence: Some(fence),
            },
            UseIntent {
                target: UseTarget::Item(operand(source)?),
                use_with: None,
                use_with_map_item: Some(MapUseTarget::Item(operand(target)?)),
                use_with_position: None,
            },
            Some(&view),
        )
        .await
        .ok_or("craft")?;
        assert_eq!(used.disposition, UseDisposition::Committed);
    }
    assert_eq!(quantity(h, source).await?, 0);
    assert_eq!(quantity(h, target).await?, targets - 7);
    assert_eq!(quantity(h, product).await?, 7);
    Ok(())
}

fn tile(p: Position) -> TilePos {
    TilePos {
        x: p.x,
        y: p.y,
        floor: p.floor,
    }
}

async fn repair(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    h: &Harness,
    wall: &Callback,
    first: u64,
) -> TestResult {
    let target = wall.selector.native.as_ref().ok_or("hammer site")?;
    let reset = Duration::from_millis(wall.effects.reset_after_ms.ok_or("wall timer")?.into());
    for n in 1..=6 {
        let result = super::rottin_bushwhacking_fixtures::use_quest_tool(
            owner,
            admitted,
            tile(target.position),
            target.ordinal,
            first + n,
            71,
        )
        .await?;
        assert_eq!(result, UseDisposition::Committed, "repair {n}");
        assert_eq!(track(h, ROTTIN_WALLCOUNT).await?, i64::try_from(n)?);
        let map = owner.bundle_map().ok_or("camp")?;
        let due = map.facts.next_movement_decay_time().ok_or("wall decay")?;
        assert_eq!(map.facts.expire_movement_items(due - 1), 0);
        assert_eq!(map.facts.expire_movement_items(due), 1);
        owner.clock_origin = owner.clock_origin.checked_sub(reset).ok_or("wall clock")?;
    }
    assert_eq!(quantity(h, HAMMER).await?, 1);
    Ok(())
}

async fn merchants(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    h: &Harness,
    wave: &Callback,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("player")?;
    let room = wave.effects.encounter.as_ref().ok_or("merchant room")?;
    let entrance = tile(wave.effects.merchant_entrance.ok_or("entrance")?);
    let ground = wave.selector.appearance.ok_or("trap ground")?;
    let mut sites = Vec::new();
    let map = owner.bundle_map().ok_or("clearing")?;
    for y in room.room_min.y..=room.room_max.y {
        for x in room.room_min.x..=room.room_max.x {
            let p = Position {
                x,
                y,
                floor: room.room_min.floor,
            };
            if let Some(base) = map.overlay.base().tile(x, y, p.floor)
                && let Some((ordinal, _)) = base.ground()
                && base.appearance(ordinal) == Some(ground)
                && base.ids().len() == 1
                && !room.monsters.iter().any(|monster| monster.position == p)
                && !map
                    .facts
                    .quest_callback_blocked(map.overlay.base(), tile(p), false)
            {
                sites.push((p, ordinal));
            }
        }
    }
    assert!(sites.len() >= 5, "trap sites: {sites:?}");
    sites.truncate(5);
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|_| "quest fence")?
        .ok_or("quest fence")?
        .item_fence();
    for (n, &(p, ordinal)) in (1..).zip(&sites) {
        travel(owner, &admitted, p).await?;
        let inventory = owner
            .root
            .read_item_use_inventory(owner.character, owner.holder, fence)
            .await
            .map_err(debug)?;
        let net = inventory
            .backpack
            .ok_or("backpack")?
            .entries
            .into_iter()
            .find(|entry| entry.item.definition.production_key == NET)
            .ok_or("issued net")?
            .item
            .item_instance_id;
        assert_eq!(
            place_net(owner, admitted, tile(p), ordinal, 60 + n, net).await?,
            UseDisposition::Committed,
            "net {n} at {p:?}"
        );
        assert_eq!(
            track(
                h,
                "oteryn:quest-progress/crystalserver/kv/rottinwood-trap-count"
            )
            .await?,
            i64::try_from(n)?
        );
    }
    assert_eq!(quantity(h, NET).await?, 0);
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        local(wave.teleport.ok_or("hideout")?)
    );
    let map = owner.bundle_map().ok_or("entrance")?;
    assert!(
        map.facts
            .quest_callback_blocked(map.overlay.base(), entrance, false)
    );
    drain_next(owner).await?;
    {
        let runtime = owner.runtime.lock().await;
        let live = runtime.current_live_creature_census().map_err(debug)?;
        assert_eq!(
            live.iter()
                .filter(|a| runtime
                    .matches_live_creature_identity(**a, room.monsters[0].creature.as_bytes()))
                .count(),
            room.monsters.len()
        );
    }
    drain_next(owner).await?;
    let map = owner.bundle_map().ok_or("entrance")?;
    assert!(
        !map.facts
            .quest_callback_blocked(map.overlay.base(), entrance, false)
    );
    for (n, &(p, _)) in (1..).zip(&sites) {
        travel(owner, &admitted, p).await?;
        let map = owner.bundle_map().ok_or("entrance")?;
        let entries = map.facts.movement_items(tile(p));
        let captured = entries
            .iter()
            .find(|e| e.facts.appearance_id == 12189)
            .ok_or("captured merchant")?;
        let EntrySource::Added(id) = captured.source else {
            return Err("merchant handle".into());
        };
        // World uses share a one-second action clock.
        owner.clock_origin -= std::time::Duration::from_secs(2);
        let used = owner
            .use_craft(
                actor,
                UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: 70 + n,
                    item_fence: Some(fence),
                },
                UseIntent {
                    target: UseTarget::Item(std::num::NonZeroU64::MIN),
                    use_with: None,
                    use_with_map_item: None,
                    use_with_position: None,
                },
                Some(ItemKey::MapAdded(id.get())),
                None,
            )
            .await
            .ok_or("release merchant")?;
        assert_eq!(used.disposition, UseDisposition::Committed);
        assert_eq!(
            track(
                h,
                "oteryn:quest-progress/crystalserver/kv/rottinwood-corpsecount"
            )
            .await?,
            i64::try_from(n)?
        );
        assert_eq!(quantity(h, PLATINUM).await?, 10 + i64::try_from(n)?);
    }
    Ok(())
}
async fn place_net(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    pos: TilePos,
    ordinal: u8,
    command_id: u64,
    source: [u8; 16],
) -> TestResult<UseDisposition> {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(crate::gameplay_transport::map_door::WORLD_USE_WITH_COOLDOWN)
        .ok_or("world action clock")?;
    let actor = admitted.runtime_actor.ok_or("tool user")?;
    let map = owner.bundle_map().ok_or("map")?;
    let key = crate::map::view::placement_key(pos, ordinal).ok_or("tool target site")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let target = WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    };
    let intent = UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(target)),
        use_with_position: None,
    };
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|_| "fence")?
        .ok_or("fence")?;
    let outcome = owner
        .tame_mount(
            actor,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id,
                item_fence: Some(fence.item_fence()),
            },
            intent,
            Some(ItemKey::Instance(source)),
            None,
            false,
        )
        .await
        .map_err(|()| "quest tool USE route")?;
    Ok(outcome.map_or(UseDisposition::NothingToUse, |result| result.disposition))
}
async fn drain_next(owner: &mut ComposedFreshAdmission<'_, '_, '_>) -> TestResult {
    let due = owner
        .states
        .quest_callbacks
        .next_encounter_due_us()
        .ok_or("merchant scene deadline")?;
    owner.clock_origin = std::time::Instant::now()
        .checked_sub(std::time::Duration::from_micros(due))
        .ok_or("scene clock")?;
    owner.drain_quest_encounter_deadlines().await;
    Ok(())
}
