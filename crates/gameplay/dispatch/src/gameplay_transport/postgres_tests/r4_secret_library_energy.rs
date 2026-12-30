use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult, fixture::debug,
    m39_bone_journey_fixtures::carried, quest_world_callbacks_fixtures::callback,
    the_way_of_the_monk_journey_fixtures as journey,
};
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::item_view::{ItemKey, SessionItemView, inventory_from_backpack};
use crate::map::{overlay::TilePos, view::MapFacts};
use UseDisposition::{Committed, Rejected};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget,
};

async fn charge(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult {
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
        Ok((instance, handle, i64::from(item.quantity)))
    };
    let (_, stone, _) = operand("oteryn:item.tibia.i28709")?;
    let (_, rod, _) = operand("oteryn:item.tibia.i27847")?;
    let actor = admitted.runtime_actor.ok_or("recipe actor")?;
    let use_pair = async |command_id, source, target, view: &SessionItemView| {
        crate::gameplay_transport::mining::dispatch_map_use(
            owner,
            actor,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id,
                item_fence: Some(fence),
            },
            UseIntent {
                target: UseTarget::Item(source),
                use_with: None,
                use_with_map_item: Some(MapUseTarget::Item(target)),
                use_with_position: None,
            },
            Some(view),
        )
        .await
    };
    assert_eq!(
        use_pair(7421, stone, rod, &view)
            .await
            .ok_or("stone on rod")?
            .disposition,
        Committed
    );
    Ok(())
}
async fn use_quest_tool(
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

#[test]
fn museum_mining_and_charged_rod_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    journey::run(
        "museum_mining_and_charged_rod_postgres",
        "oteryn:quest.the_secret_library_quest",
        vec![(33212, 32081), (33216, 32108), (33339, 32117)],
        async move |j| {
            let beside = |p: Position| Position { x: p.x - 1, ..p };
            let tile = |p: Position| TilePos {
                x: p.x,
                y: p.y,
                floor: p.floor,
            };
            let p = Position {
                x: 33212,
                y: 32081,
                floor: -9,
            };
            j.seat(beside(p)).await?;
            j.use_at(p, 1, Committed).await?;
            assert_eq!(carried(j.h, 27847).await?, 1);
            super::worn_gear_fixtures::seed_in_the_backpack(
                j.h,
                &[(91, "oteryn:item.tibia.i3456", 21)],
            )
            .await?;
            let mine = callback("secret-library/museum-mine-1")?
                .selector
                .native
                .ok_or("mine")?;
            j.seat(beside(mine.position)).await?;
            for (command, expected) in [(7401, Committed), (7402, Rejected), (7403, Rejected)] {
                assert_eq!(
                    use_quest_tool(
                        &mut j.owner,
                        j.admitted,
                        tile(mine.position),
                        mine.ordinal,
                        command,
                        super::fixture::id(91)
                    )
                    .await?,
                    expected
                );
            }
            assert_eq!(
                carried(j.h, 27867).await?
                    + carried(j.h, 27868).await?
                    + carried(j.h, 27869).await?,
                1
            );
            assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_spell_item_temporal_schedules WHERE duration_millis=60000").fetch_one(&j.h.pool).await?,1);
            let chest = callback("secret-library/museum-rod")?
                .selector
                .native
                .ok_or("stone")?;
            j.seat(beside(chest.position)).await?;
            j.use_at(chest.position, chest.ordinal, Committed).await?;
            charge(&j.owner, &j.admitted).await?;
            let bytes:Vec<u8>=sqlx::query_scalar("SELECT uuid_send(item_instance_id) FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i28708' AND lifecycle=1").fetch_one(&j.h.pool).await?;
            let rod = bytes.try_into().map_err(|_| "rod id")?;
            for (key, command, result) in [
                ("museum-recharge-33221-32095", 7430, Committed),
                ("museum-final", 7431, Committed),
                ("museum-final", 7432, Rejected),
            ] {
                let s = callback(&format!("secret-library/{key}"))?
                    .selector
                    .native
                    .ok_or("basin")?;
                j.seat(beside(s.position)).await?;
                assert_eq!(
                    use_quest_tool(
                        &mut j.owner,
                        j.admitted,
                        tile(s.position),
                        s.ordinal,
                        command,
                        rod
                    )
                    .await?,
                    result
                );
            }
            assert_eq!(sqlx::query_scalar::<_,i64>("SELECT expires_ms-opened_ms FROM game_quest_passage_windows WHERE transition_key LIKE 'charge/%'").fetch_one(&j.h.pool).await?,15000);
            Ok(())
        },
    )
}
