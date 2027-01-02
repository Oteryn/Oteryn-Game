//! A player who pushes an NPC is refused, even toward a free tile.
use super::fixture::{Harness, debug, fence, run};
use super::{Dependencies, TestResult};
use crate::foundation::{ChannelContentPin, MovementFacing, NpcPlacement};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::gameplay_transport::world_spatial::VisibleKind;
use oteryn_protocol_oteryn::creature_push::{CreaturePushDisposition, CreaturePushIntent};
use oteryn_protocol_oteryn::world_spatial::ActorPosition;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

/// Canary game.cpp:1878: the push of an NPC answers "Not enough room", and the NPC stays.
#[test]
fn pushing_an_npc_toward_a_free_tile_finds_not_enough_room_and_moves_nobody_postgres() -> TestResult
{
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "NPC push test thread panicked")??;
    Ok(())
}

fn scenario() -> TestResult {
    run(async |admin| {
        let harness = Harness::create(admin, "creature_push_npc", true).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = fence(1)?.runtime_scope.world_id();
        let deps = Dependencies::with_content_and_capacity(
            ChannelContentPin::test(world),
            crate::content::qualify_native_entry_room(world).map_err(debug)?,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
            3,
        )?;
        let owner = deps.owner(&harness, &authority);
        deps.initialize(&owner).await;
        let npc = {
            let mut runtime = deps.runtime.lock().await;
            runtime
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            let start = runtime
                .read_actor_position(deps.actor)
                .map_err(debug)?
                .position();
            runtime
                .place_dynamic_npc(
                    "oteryn:npc.cipfried",
                    NpcPlacement {
                        x: u16::try_from(start.x + 1)?,
                        y: u16::try_from(start.y)?,
                        floor: i8::try_from(-start.floor)?,
                        direction: MovementFacing::South,
                    },
                )
                .map_err(debug)?
        };
        let shown = async || -> TestResult<_> {
            let view = owner
                .observe_projected_entities(deps.actor, SelectedCapabilities::NONE)
                .await
                .map_err(debug)?;
            let entry = view
                .entities
                .into_iter()
                .find(|entry| entry.identity == npc.placement_identity())
                .ok_or("the NPC is not visible")?;
            Ok(entry)
        };
        let before = shown().await?;
        assert_eq!(before.kind, VisibleKind::Npc);
        let pushed = owner
            .push_creature_now(
                deps.actor,
                deps.admitted.game_session_id,
                CreaturePushIntent {
                    target: EntityRef {
                        identity: before.identity,
                        generation: before.generation,
                    },
                    destination: ActorPosition {
                        x: before.position.x + 1,
                        ..before.position
                    },
                },
            )
            .await;
        assert_eq!(pushed, CreaturePushDisposition::NotEnoughRoom);
        assert_eq!(shown().await?.position, before.position);
        Ok(())
    })
}
