//! Channel explicit instance and base rotations share recovery with ordinary map USE.
use super::super::item_mutation_receipt::{recover, reserve};
use super::{TestResult, debug, id};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{AdmittedSession, FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::item_rotate::{Target, execute};
use crate::gameplay_transport::item_view::ItemKey;
use crate::map::overlay::TilePos;
use crate::map::view::{MapFacts, placement_key};
use oteryn_protocol_oteryn::item_rotate;
use oteryn_protocol_oteryn::world_object::{
    UseDisposition, UseTarget, WorldObjectTarget, decode_use_result, encode_use_intent,
};

pub(super) async fn channel(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    pool: &sqlx::PgPool,
) -> TestResult {
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 12, 14, 15, 693])
            .ok_or("rotation capabilities")?;
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .contains(item_rotate::CAPABILITY_ITEM_ROTATE_V1)
    );
    let item = id(73);
    let fence = admitted.item_fence.ok_or("rotation fence")?;
    let map = owner.bundle_map().ok_or("bundle map")?;
    let at = TilePos {
        x: 7,
        y: 0,
        floor: -7,
    };
    let key = placement_key(at, 1).ok_or("placement")?;
    let map_revision = owner.terrain_scope().ok_or("terrain scope")?.map_revision;
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
        VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item','oteryn:item.tibia.i2358','definition-r1',1,1,encode($1,'hex')::uuid)")
        .bind(item.as_slice()).bind(admitted.world_id.as_bytes().as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_ground_locations(item_instance_id,world_id,channel_id,runtime_scope_ownership_generation,spatial_position,
        corpse_ref,map_revision,content_revision,native_room_placement_context,stack_ordinal)
        VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4::text::numeric,
          int4send(7)||int4send(0)||int2send(-7::smallint),decode('01','hex'),$5,'definition-r1',
          decode('01','hex'),nextval('game_item_ground_stack_ordinal_seq'))")
        .bind(item.as_slice()).bind(admitted.world_id.as_bytes().as_slice()).bind(admitted.channel_id.as_bytes().as_slice())
        .bind(fence.scope_ownership_generation.get().to_string()).bind(map_revision).execute(&mut *tx).await?;
    tx.commit().await?;

    let intent = item_rotate::encode(&UseTarget::Item(std::num::NonZeroU64::MIN)).map_err(debug)?;
    let (stream, reference) = reserve(owner, &admitted, &intent)?;
    let (result, committed) = crate::durability::with_stalled_commit_response(execute(
        owner,
        admitted,
        reference.command_id().get(),
        Target::Item(ItemKey::Instance(item)),
        &intent,
    ))
    .await;
    assert!(committed);
    assert!(
        result.is_none(),
        "the command remains unresolved until recovery"
    );
    drop(stream);
    let (next, payload) = recover(owner, admitted, reference).await?;
    admitted = next;
    assert_eq!(
        decode_use_result(&payload).map_err(debug)?,
        UseDisposition::Committed
    );

    let placement = [&map.overlay.base().digest()[..], &key.to_be_bytes()].concat();
    for legacy in [false, true] {
        if legacy {
            tokio::time::sleep(crate::gameplay_transport::map_door::WORLD_ACTION_COOLDOWN).await;
        }
        let target = WorldObjectTarget {
            placement: placement.clone(),
            expected_revision: map.facts.object_revision(key),
        };
        let intent = if legacy {
            encode_use_intent(&target).map_err(debug)?
        } else {
            item_rotate::encode(&UseTarget::WorldObject(target.clone())).map_err(debug)?
        };
        let (stream, reference) = reserve(owner, &admitted, &intent)?;
        if legacy {
            let result = owner
                .use_world_object(
                    admitted.runtime_actor.ok_or("actor")?,
                    UseCommand {
                        game_session_id: admitted.game_session_id,
                        command_id: reference.command_id().get(),
                        item_fence: Some(fence),
                    },
                    target,
                )
                .await;
            assert_eq!(result.disposition, UseDisposition::Committed);
        } else {
            assert_eq!(
                execute(
                    owner,
                    admitted,
                    reference.command_id().get(),
                    Target::Map(target),
                    &intent
                )
                .await,
                Some(UseDisposition::Committed)
            );
        }
        // Lose the connection after the write but before the result reaches ingress.
        drop(stream);
        let (next, payload) = recover(owner, admitted, reference).await?;
        admitted = next;
        assert_eq!(
            decode_use_result(&payload).map_err(debug)?,
            UseDisposition::Committed
        );
    }
    assert_eq!(map.facts.object_revision(key), 2);
    Ok(())
}
