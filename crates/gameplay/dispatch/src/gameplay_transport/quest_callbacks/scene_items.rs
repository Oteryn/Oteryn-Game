//! Source scene custody changes reuse the map MINT and durable item-loop owners.
use super::*;
mod movement;
use crate::durability::item_loop_move::{
    LoopDestination, LoopGround, LoopMoveRequest, SourceSceneItemMove,
};
use crate::gameplay_transport::item_move::{LoopMove, LoopTarget};
use crate::gameplay_transport::item_view::ItemKey;
use crate::gameplay_transport::loop_move;
use oteryn_protocol_oteryn::item_view::WorldTilePosition;
use sha2::{Digest, Sha256};

use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::scene_items::SceneItem;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::scene_items::{PreparedSceneItems, ScenePublication};

impl ComposedFreshAdmission<'_, '_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn prepare_scene_items(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        command: UseCommand,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        revision: u64,
        fence: Option<CurrentCharacterGameplayFence>,
    ) -> Result<Option<PreparedSceneItems>, UseDisposition> {
        self.quests()
            .prepare_scene_items(permit, actor, command, map, callback, key, revision, fence)
            .await
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "binds the selected roots to the exact map, content and command"
    )]
    pub(in crate::gameplay_transport) async fn prepare_scene_item_batch(
        &self,
        map: &BundleMap,
        native_state: &crate::content::native_gameplay::NativeGameplayState,
        index: &crate::content::item_ref::ItemDefinitionIndex,
        command: UseCommand,
        key: u64,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        context: &QuestWorldContext,
        items: Vec<SceneItem>,
        checked_drop: bool,
        close: bool,
    ) -> Result<PreparedSceneItems, UseDisposition> {
        let refusal = UseDisposition::Rejected;
        let mut moves = Vec::with_capacity(items.len());
        let mut destinations = Vec::with_capacity(items.len());
        for (item, from, to, exact_ground) in items {
            let mut hash = Sha256::new()
                .chain_update(b"oteryn:quest-scene-item:v1")
                .chain_update(command.command_id.to_be_bytes())
                .chain_update(key.to_be_bytes())
                .chain_update(self.reset_epoch.to_be_bytes());
            match item {
                ItemKey::Instance(id) => hash.update(id),
                ItemKey::MapBase {
                    bundle_digest,
                    placement_key,
                    ..
                } => {
                    hash.update(bundle_digest);
                    hash.update(placement_key.to_be_bytes());
                }
                _ => return Err(refusal),
            }
            let digest = hash.finalize();
            let mut bytes = [0; 8];
            bytes.copy_from_slice(&digest[..8]);
            let id = CommandId::new(u64::from_be_bytes(bytes).max(1)).map_err(|_| refusal)?;
            let command_ref = CommandRef::new(command.game_session_id, id);
            let to = WorldTilePosition {
                x: i32::from(to.x),
                y: i32::from(to.y),
                floor: i16::from(to.floor),
            };
            let drop_cell = if checked_drop {
                loop_move::checked_source_drop_cell
            } else {
                loop_move::source_drop_cell
            };
            let spatial_position = drop_cell(
                map.overlay.base(),
                (i32::from(from.x), i32::from(from.y), i16::from(from.floor)),
                to,
            )
            .map_err(|_| refusal)?;
            let destination = LoopDestination::Ground(LoopGround {
                spatial_position,
                map_revision: context.map_revision.clone(),
                content_revision: context.content_revision.clone(),
                placement_context: context.placement_context.clone(),
            });
            let (instance, mint) = match item {
                ItemKey::Instance(id) => (id, None),
                ItemKey::MapBase { .. } => {
                    let prepared = loop_move::map_pickup::prepare_map_item_mint(
                        map,
                        native_state,
                        index,
                        LoopMove {
                            item,
                            count: None,
                            target: LoopTarget::Ground(to),
                            slot: None,
                        },
                        command_ref,
                        self.reset_epoch,
                        Some(from),
                        &destination,
                    )
                    .map_err(|_| refusal)?;
                    if prepared.historical_fixture {
                        return Err(refusal);
                    }
                    let mint = self
                        .root
                        .freeze_map_item_mint(self.character, self.holder, fence, prepared.mint)
                        .await
                        .map_err(|_| refusal)?;
                    (*mint.item_instance_id(), Some(mint))
                }
                _ => return Err(refusal),
            };
            moves.push(SourceSceneItemMove {
                command: command_ref,
                request: LoopMoveRequest {
                    item: instance,
                    count: None,
                    pickup_cell: Some(
                        crate::durability::map_item_mint_audit::map_item_spatial_position(
                            from.x, from.y, from.floor,
                        ),
                    ),
                    destination,
                },
                mint,
                exact_ground,
            });
            destinations.push((ItemKey::Instance(instance), to));
        }
        Ok(PreparedSceneItems {
            fence,
            moves,
            destinations,
            close,
        })
    }

    pub(super) fn scene_receipt_pending(&self, map: &BundleMap, key: u64) -> bool {
        self.quests().scene_receipt_pending(map, key)
    }

    pub(super) async fn reconcile_pending_scene_items(&self, map: &BundleMap, key: u64) -> bool {
        self.quests().reconcile_pending_scene_items(map, key).await
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn commit_scene_items(
        &self,
        permit: SpellLanePermit,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        actor: ExactActorRef,
        original_use: CommandRef,
        optional_pvp: Option<bool>,
        prepared: PreparedSceneItems,
        publication: ScenePublication,
    ) -> UseDisposition {
        self.quests()
            .commit_scene_items(
                permit,
                map,
                callback,
                key,
                actor,
                original_use,
                optional_pvp,
                prepared,
                publication,
            )
            .await
    }
}
