//! Basic Cyclopedia on the real admitted connection, owner option A.

pub mod atlas;
pub mod content;
pub mod overview;
pub mod respawn;
pub mod speed;
pub mod step;

use crate::domain::cyclopedia::{BasicArea, MapAction, Point};
use crate::durability::DurabilityError;
use crate::durability::character_cyclopedia::{CyclopediaPremiumGate, DiscoveryRoster, MapRequest};
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::item_fee_burn::FeeChangeFacts;
use crate::durability::item_mint_audit::Type2Transaction;
use crate::durability::npc_purchase::{NpcPurchaseGate, PurchaseService};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::host::{ProgressionHost, ProgressionOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::OfferedCapability;
use oteryn_gameplay_dispatch_core::gameplay_transport::charm_progression::DISCOVERY;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession;
use oteryn_gameplay_dispatch_core::gameplay_transport::guild_intent::GuildReply;
use oteryn_protocol_oteryn::cyclopedia as wire;
use sha2::{Digest, Sha256};

pub struct PinnedDiscoveryRoster {
    pub digest: [u8; 32],
    pub subareas: DiscoveryRoster,
}

pub fn discovery_roster(map: &crate::map::boot::BundleMap) -> DiscoveryRoster {
    static PINNED: std::sync::Mutex<Option<PinnedDiscoveryRoster>> = std::sync::Mutex::new(None);
    let base = map.overlay.base();
    let digest = base.digest();
    let mut pinned = PINNED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(roster) = pinned.as_ref().filter(|roster| roster.digest == digest) {
        return roster.subareas.clone();
    }
    let subareas: DiscoveryRoster = BasicArea::embedded()
        .map_or_else(Vec::new, |sampling| {
            discoverable_subareas(&base.subareas, &sampling, |pos| map.facts.doors().at(pos))
        })
        .into();
    *pinned = Some(PinnedDiscoveryRoster {
        digest,
        subareas: subareas.clone(),
    });
    subareas
}

pub fn discoverable_subareas(
    table: &oteryn_world_bundle::subarea::Table,
    sampling: &BasicArea,
    excluded: impl Fn(crate::map::overlay::TilePos) -> bool,
) -> Vec<(u32, u32)> {
    let excluded = &excluded;
    let mut runs = std::collections::BTreeMap::<u32, Vec<_>>::new();
    for run in &table.runs {
        runs.entry(run.subarea).or_default().push(run);
    }
    table
        .areas
        .iter()
        .filter_map(|area| {
            let main = area
                .parent
                .filter(|id| DISCOVERY.mains.binary_search(id).is_ok())?;
            // Native runs are admitted walkable membership. Follow the discovery sampler's
            // run order, cap and door exclusion, and require an entry tile that can roll POIs.
            let cells = || {
                runs.get(&area.id).into_iter().flatten().flat_map(|run| {
                    (run.begin..run.end).filter_map(move |x| {
                        let pos = crate::map::overlay::TilePos {
                            x,
                            y: run.y,
                            floor: run.floor,
                        };
                        (!excluded(pos)).then_some(Point {
                            x: i32::from(pos.x),
                            y: i32::from(pos.y),
                            floor: i16::from(pos.floor),
                        })
                    })
                })
            };
            let pool: Vec<_> = cells().take(sampling.pool_limit).collect();
            (pool.len() >= sampling.generated_count
                && cells().any(|at| {
                    pool.iter()
                        .filter(|point| !point.in_window(at))
                        .take(sampling.generated_count)
                        .count()
                        == sampling.generated_count
                }))
            .then_some((main, area.id))
        })
        .collect()
}

pub fn offered(base: &[OfferedCapability], available: bool) -> Vec<OfferedCapability> {
    let warning_id = wire::raid_warnings::CAPABILITY_CYCLOPEDIA_RAID_WARNINGS_V1;
    let mut offers: Vec<_> = base
        .iter()
        .copied()
        .filter(|c| c.id != wire::CAPABILITY_CYCLOPEDIA_MAP_V1 && c.id != warning_id)
        .collect();
    if available {
        let at = offers.partition_point(|c| c.id < wire::CAPABILITY_CYCLOPEDIA_MAP_V1);
        offers.insert(
            at,
            OfferedCapability {
                id: wire::CAPABILITY_CYCLOPEDIA_MAP_V1,
                requires: &[],
            },
        );
        let at = offers.partition_point(|c| c.id < warning_id);
        offers.insert(
            at,
            OfferedCapability {
                id: warning_id,
                requires: &[wire::CAPABILITY_CYCLOPEDIA_MAP_V1],
            },
        );
    }
    offers
}

pub struct Premium<'a>(pub Option<&'a oteryn_gameplay_dispatch_core::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator>);

impl CyclopediaPremiumGate for Premium<'_> {
    async fn premium(
        &self,
        tx: &mut Type2Transaction<'_>,
        account: [u8; 16],
    ) -> Result<bool, DurabilityError> {
        match self.0 {
            Some(gate) => {
                gate.authorize(tx, account, &PurchaseService::Blessing(String::new()))
                    .await
            }
            None => Ok(false),
        }
    }
}

impl<H: ProgressionHost> ProgressionOwner<'_, '_, '_, '_, H> {
    pub fn cyclopedia_content(&self) -> Option<()> {
        crate::gameplay_transport::cyclopedia::content::admit_world(
            self.active_generation,
            self.movement_cells(),
        )
    }

    pub async fn cyclopedia_basic_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        kind: u32,
        payload: &[u8],
    ) -> GuildReply {
        if !admitted
            .continuity
            .selected_capabilities
            .contains(wire::CAPABILITY_CYCLOPEDIA_MAP_V1)
        {
            return GuildReply::Rejected;
        }
        let (Some(actor), Some(fence)) = (admitted.runtime_actor, admitted.item_fence) else {
            return GuildReply::Rejected;
        };
        if kind == wire::COMMAND_TYPE_CYCLOPEDIA_QUERY && payload.first() == Some(&255) {
            if CommandId::new(id).is_err() {
                return GuildReply::Rejected;
            }
            return crate::gameplay_transport::cyclopedia::atlas::dispatch(self, admitted, payload)
                .await;
        }
        let Ok(intent) = wire::decode_request(kind, payload) else {
            return GuildReply::Rejected;
        };
        let Ok(id) = CommandId::new(id) else {
            return GuildReply::Rejected;
        };
        let trade_permit = if intent.operation == 4 {
            let Some(permit) = self.host.optional_spell_lane_permit().await else {
                return GuildReply::Rejected;
            };
            if !self
                .states
                .player_trades
                .physical_service(admitted.game_session_id)
            {
                return GuildReply::Rejected;
            }
            Some(permit)
        } else {
            None
        };
        let Some(current) =
            oteryn_gameplay_dispatch_core::gameplay_transport::character_gameplay_fence::current(
                self,
                admitted.game_session_id,
                false,
            )
            .await
        else {
            return GuildReply::Rejected;
        };
        if current.item_fence() != fence
            || fence.game_session_id != admitted.game_session_id
            || fence.connection_generation.get() != admitted.continuity.connection_generation
        {
            return GuildReply::Rejected;
        }
        let mut slot = self.revision_sequencer.acquire(fence.character_id).await;
        let mut runtime = self.runtime.lock().await;
        let binding = runtime.binding();
        if admitted.world_id != binding.world_id()
            || Some(admitted.channel_id) != binding.channel_id()
            || fence.runtime_scope != binding.runtime_scope()
            || fence.scope_ownership_generation != binding.scope_generation()
            || runtime.owner_fence().is_err()
            || !runtime
                .player_control_facts(actor, admitted.game_session_id)
                .is_ok_and(|f| f.control_loss.is_none())
        {
            return GuildReply::Rejected;
        }
        let Some(position) = oteryn_gameplay_dispatch_core::gameplay_transport::bundle_map_position::bundle_map_position(&mut runtime, self.movement_cells(), actor)
        else {
            return GuildReply::Rejected;
        };
        let at = Point {
            x: position.at.x,
            y: position.at.y,
            floor: position.at.floor,
        };
        if intent.operation == 5 {
            return self
                .bundle_map()
                .and_then(|map| {
                    crate::gameplay_transport::cyclopedia::atlas::page(
                        &map.overlay.base().subareas,
                        intent.amount,
                    )
                })
                .map(GuildReply::Payload)
                .unwrap_or(GuildReply::Rejected);
        }
        // Membership is resolved from the server-owned position, never the legacy wire alias.
        let Some(area) = crate::gameplay_transport::cyclopedia::content::admit_at(self, at) else {
            return GuildReply::Rejected;
        };
        let action = match intent.operation {
            0 => MapAction::Query,
            1 => MapAction::Start,
            2 => MapAction::Shuffle,
            3 => MapAction::Find,
            4 => MapAction::Donate(intent.amount),
            _ => return GuildReply::Rejected,
        };
        let derive = |tag: &[u8]| {
            oteryn_gameplay_dispatch_core::gameplay_transport::npc_trade_command::derived(
                tag,
                admitted.game_session_id,
                id.get(),
            )
        };
        let fee_definitions = if matches!(action, MapAction::Donate(_)) {
            let Some((gold, platinum, crystal)) =
                oteryn_gameplay_dispatch_core::gameplay_transport::npc_command::bank_coin_definitions(self, &runtime)
            else {
                return GuildReply::Rejected;
            };
            let Some(index) =
                oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index(
                    &runtime,
                    self.active_generation,
                )
            else {
                return GuildReply::Rejected;
            };
            let Some(revision) = index.revision(DISCOVERY.backpack) else {
                return GuildReply::Rejected;
            };
            let fallback = crate::durability::item_mint::TypedDefinitionRef {
                family: "Item".into(),
                production_key: DISCOVERY.backpack.into(),
                revision_ref: revision.into(),
            };
            Some((gold, platinum, crystal, fallback))
        } else {
            None
        };
        drop(runtime);
        let fee = if let Some((gold, platinum, crystal, fallback)) = fee_definitions {
            let backpack = match self
                .root
                .read_character_backpack(self.character, fence.character_id)
                .await
            {
                Ok(b) => b,
                Err(_) => return GuildReply::Unavailable,
            };
            let Some(native) = self
                .active_generation
                .and_then(crate::content::ActiveGeneration::native_gameplay)
            else {
                return GuildReply::Rejected;
            };
            let definition = backpack
                .as_ref()
                .map(|b| &b.backpack.definition)
                .unwrap_or(&fallback);
            let Ok(backpack) = oteryn_gameplay_items::item_ref_admission::generation_item_facts(
                native, definition,
            ) else {
                return GuildReply::Rejected;
            };
            Some(FeeChangeFacts {
                item_instance_ids: [
                    derive(b"cyclopedia:change:0"),
                    derive(b"cyclopedia:change:1"),
                ],
                gold,
                platinum,
                crystal,
                backpack,
            })
        } else {
            None
        };
        let mut hash = Sha256::new();
        hash.update(b"oteryn:cyclopedia-command:v1");
        hash.update(kind.to_be_bytes());
        hash.update(payload);
        let request = MapRequest {
            command: CommandRef::new(admitted.game_session_id, id),
            action,
            binding: hash.finalize().into(),
            occurrence: derive(b"cyclopedia:occurrence"),
            bundle: area.digest,
            area: area.area,
            legacy_area: area.legacy_area,
            main_areas: area.main_areas,
            subarea: area.subarea,
            subareas: area.subareas,
            milestone_subareas: discovery_roster(position.map),
            epoch: self.reset_epoch,
            pool: area.pool,
            at,
            fee,
            transaction: derive(b"cyclopedia:fee"),
            event: derive(b"cyclopedia:event"),
            now: oteryn_gameplay_dispatch_core::gameplay_transport::npc_trade_command::unix_ms_now(
            ),
        };
        {
            let mut runtime = self.runtime.lock().await;
            let binding = runtime.binding();
            if binding.runtime_scope() != fence.runtime_scope
                || binding.scope_generation() != fence.scope_ownership_generation
                || runtime.owner_fence().is_err()
                || !runtime
                    .player_control_facts(actor, admitted.game_session_id)
                    .is_ok_and(|facts| facts.control_loss.is_none())
                || oteryn_gameplay_dispatch_core::gameplay_transport::bundle_map_position::bundle_map_position(&mut runtime, self.movement_cells(), actor)
                    .is_none_or(|position| {
                        position.at.x != at.x
                            || position.at.y != at.y
                            || position.at.floor != at.floor
                    })
            {
                return GuildReply::Rejected;
            }
        }
        if action == MapAction::Find && slot.cursor(self.root, self.character).await.is_err() {
            return GuildReply::Unavailable;
        }
        // The refresh below reads the row this command commits, not the copy before it.
        let writing = self.states.owner_copies.writing(
            oteryn_gameplay_dispatch_core::gameplay_transport::owner_copy::Whose::Session(
                admitted.game_session_id,
            ),
            oteryn_gameplay_dispatch_core::gameplay_transport::owner_copy::Part::Discovery,
        );
        let committed = slot
            .cyclopedia(
                self.root,
                self.character,
                self.holder,
                current,
                request,
                &Premium(self.premium_coordinator),
            )
            .await;
        drop(writing);
        match committed {
            Ok(commit) => {
                let Ok(mut result) = wire::decode_retained_result(&commit.bytes) else {
                    return GuildReply::Unavailable;
                };
                for (_, _, floor) in &mut result.visible {
                    *floor = -*floor;
                }
                let Ok(bytes) = wire::encode_wire_result(&result) else {
                    return GuildReply::Unavailable;
                };
                if commit.discovered_now {
                    self.states.tutorial_sessions.notice(
                        admitted.game_session_id,
                        oteryn_protocol_oteryn::tutorial_notices::TutorialNotice::StatusText(
                            "Subarea discovered! All seven points of interest found.".into(),
                        ),
                    );
                }
                if let Some(message) = commit.area_notice {
                    self.states.tutorial_sessions.notice(
                        admitted.game_session_id,
                        oteryn_protocol_oteryn::tutorial_notices::TutorialNotice::StatusText(
                            message.into(),
                        ),
                    );
                }
                drop(slot);
                // The donation is complete; respawn initialization acquires its own lane.
                drop(trade_permit);
                self.refresh_cyclopedia_speed(actor, admitted.game_session_id)
                    .await;
                if self.initialize_cyclopedia_respawn().await.is_err() {
                    return GuildReply::Unavailable;
                }
                GuildReply::Payload(bytes)
            }
            Err(
                CharacterProgressionError::AuthorityRejected
                | CharacterProgressionError::InvalidInput
                | CharacterProgressionError::ConflictingOccurrence,
            ) => GuildReply::Rejected,
            Err(_) => GuildReply::Unavailable,
        }
    }
}
