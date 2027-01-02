//! Query the actual NPC service before and after World actions.
use super::*;
use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
use crate::foundation::{MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements};
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::npc_talk::NpcTalkBook;
use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTalkIntent};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

const GUIDE: &str = "oteryn:npc.guide_alexena";

pub(super) async fn place(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    p: &mut AdmittedSession,
) -> TestResult<EntityRef> {
    negotiate(
        o,
        p,
        oteryn_protocol_oteryn::npc_service::CAPABILITY_NPC_SERVICE_V1,
    )?;
    let catalogue = NpcDataCatalogue::load(
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
        std::ffi::OsStr::new("world"),
        npc_catalogue_preproduction_limits(),
    )
    .map_err(debug)?;
    let model = catalogue.service_model_for_project().map_err(debug)?;
    o.states.chat.install_npc_talk(std::sync::Arc::new(
        NpcTalkBook::from_model_with_native_quests(&model, &[GUIDE]),
    ));
    o.states.chat.set_npc_service(p.game_session_id);
    let pos = cell(mummy::bindings().ok_or("binding")?.jars[0])?;
    let mut rt = o.runtime.lock().await;
    rt.place_npcs(
        &NpcPlacementTable {
            npcs: vec![NpcPlacements {
                key: GUIDE.into(),
                placements: vec![NpcPlacement {
                    x: pos.x + 1,
                    y: pos.y + 1,
                    floor: pos.floor,
                    direction: MovementFacing::North,
                }],
            }],
        },
        |_| true,
        true,
    )
    .map_err(debug)?;
    let npc = rt
        .visible_entities()
        .npcs
        .into_iter()
        .find(|n| rt.npc_key(n.actor) == Some(GUIDE))
        .ok_or("guide")?;
    Ok(EntityRef {
        identity: npc.actor.placement_identity(),
        generation: npc.generation,
    })
}

pub(super) async fn ask(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    p: &AdmittedSession,
    guide: EntityRef,
    id: u64,
    expected: &str,
) -> TestResult {
    seat(
        o,
        p,
        east(cell(mummy::bindings().ok_or("binding")?.jars[0])?),
    )
    .await?;
    for (offset, text) in ["hi", "horestis", "Horestis", "bye"]
        .into_iter()
        .enumerate()
    {
        advance(o)?;
        let reply = o
            .npc_talk(
                p.runtime_actor.ok_or("actor")?,
                UseCommand {
                    game_session_id: p.game_session_id,
                    command_id: id + u64::try_from(offset)?,
                    item_fence: p.item_fence,
                },
                NpcTalkIntent {
                    npc_actor: guide,
                    text: text.into(),
                },
            )
            .await;
        assert!(!reply.unknown && !reply.inventory_changed);
        assert_eq!(reply.disposition, NpcIntentDisposition::Ok);
        if text.eq_ignore_ascii_case("horestis") {
            assert_eq!(
                reply.conversation.ok_or("no guide answer")?.lines,
                [expected]
            );
        }
    }
    Ok(())
}
