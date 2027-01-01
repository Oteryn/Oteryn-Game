//! Manual loot is a batch of the existing item loop's conserved moves, in one transaction.
use super::*;
use crate::durability::character_quick_loot as settings_owner;
use crate::durability::item_loop_move::CUSTODY_ITEMS;
use oteryn_gameplay_items::quick_loot::{
    Corpse, LootCategory, LootItem, LootSettings, MAX_NEARBY_CORPSES, MAX_TRANSFERS_PER_COMMAND,
    ManualLootMode, ManualLootPlan, Recipient, TransferCommit, execute_bounded_plan,
    plan_manual_loot,
};
use oteryn_protocol_oteryn::quick_loot::{
    self as wire, QuickLootAction, QuickLootCategory, QuickLootDestination, QuickLootDestinations,
    QuickLootItemResult, QuickLootRecipient, QuickLootRequest, QuickLootResult,
};

#[derive(Clone, Copy)]
pub(super) struct MoveContext {
    pub(super) source: MoveSource,
    pub(super) ordinal: i16,
}

#[derive(Clone, Copy)]
pub(super) enum MoveSource {
    Corpse {
        id: [u8; 16],
        cell: [u8; 10],
        stack_ordinal: i64,
    },
    Carried([u8; 16]),
}

pub fn is_loot_coin(definition: &TypedDefinitionRef) -> bool {
    definition.family == "Item"
        && CUSTODY_ITEMS
            .coins
            .contains(&definition.production_key.as_str())
}

const _: () = {
    assert!(LootCategory::ALL.len() == QuickLootCategory::ALL.len());
    let mut index = 0;
    while index < LootCategory::ALL.len() {
        assert!(LootCategory::ALL[index] as usize == index);
        assert!(QuickLootCategory::ALL[index] as usize == index + 1);
        index += 1;
    }
};

fn wire_refusal(refusal: LoopMoveRefusal) -> wire::QuickLootRefusal {
    use wire::QuickLootRefusal as Wire;
    match refusal {
        LoopMoveRefusal::Stale => Wire::Stale,
        LoopMoveRefusal::NoBackpack => Wire::NoBackpack,
        LoopMoveRefusal::NoRoom => Wire::NoRoom,
        LoopMoveRefusal::Blocked => Wire::Blocked,
        LoopMoveRefusal::NotSupported | LoopMoveRefusal::NotPickupable => Wire::NotSupported,
        LoopMoveRefusal::Overweight => Wire::Overweight,
        LoopMoveRefusal::WeightUnknown => Wire::WeightUnknown,
        LoopMoveRefusal::Rejected | LoopMoveRefusal::HouseAccess => Wire::Rejected,
    }
}

fn category(value: QuickLootCategory) -> LootCategory {
    LootCategory::ALL[(value as usize) - 1]
}

pub(super) async fn assert_corpse_source(
    tx: &mut Transaction<'_, Postgres>,
    fence: &CurrentCharacterItemFence,
    item: [u8; 16],
    corpse: [u8; 16],
    cell: [u8; 10],
    stack_ordinal: i64,
) -> LoopResult<()> {
    let world = fence.runtime_scope.world_id();
    let (_, channel, instance) = ground_scope_columns(fence.runtime_scope);
    let allowed: bool = sqlx::query_scalar("SELECT EXISTS (
        SELECT 1 FROM game_item_ground_locations g
        JOIN game_item_instances i ON i.item_instance_id=g.item_instance_id
        JOIN game_item_mint_receipts r ON r.item_instance_id=i.item_instance_id
        WHERE g.item_instance_id=encode($2,'hex')::uuid
          AND g.item_instance_id=(SELECT corpse FROM game_corpse_loot_origin(encode($1,'hex')::uuid,encode($3,'hex')::uuid))
          AND NOT EXISTS (SELECT 1 FROM game_item_nested_entries WHERE parent_item_instance_id=encode($1,'hex')::uuid)
          AND g.world_id=encode($3,'hex')::uuid
          AND (g.channel_id=encode($4,'hex')::uuid OR g.instance_id=encode($9,'hex')::uuid)
          AND (g.runtime_scope_ownership_generation=$5::text::numeric OR (g.scope_kind=1 AND
              (game_dragged_rat_ground_current(i.item_instance_id,g.world_id,g.channel_id,$5::text::numeric,g.stack_ordinal)
               OR (g.runtime_scope_ownership_generation<$5::text::numeric AND
                   (game_ordinary_corpse_loop_ground(g.item_instance_id) OR game_ordinary_corpse_drag_source(g.item_instance_id))))))
          AND g.spatial_position=$6 AND g.stack_ordinal=$8
          AND i.lifecycle=1 AND r.loot_purpose_key='CORPSE_MATERIALIZATION' AND r.draw_ordinal=0
          AND CASE WHEN r.loot_table_family='PlayerDeath' THEN true
               WHEN r.corpse_top_damage_character_id IS NULL THEN
                game_bakragore_corpse_loot_proven(i.item_instance_id, encode($1,'hex')::uuid)
              ELSE g.scope_kind=1 AND (floor(extract(epoch FROM clock_timestamp())*1000)::bigint >= r.materialized_at + 10000
                OR r.corpse_top_damage_character_id=encode($7,'hex')::uuid
                OR EXISTS (SELECT 1 FROM game_party_members a JOIN game_party_members b USING(party_id)
                    WHERE a.character_id=r.corpse_top_damage_character_id AND b.character_id=encode($7,'hex')::uuid))
              END)")
        .bind(item.as_slice()).bind(corpse.as_slice()).bind(world.as_bytes().as_slice())
        .bind(channel.as_ref().map(<[u8;16]>::as_slice)).bind(fence.scope_ownership_generation.get().to_string())
        .bind(cell.as_slice()).bind(fence.character_id.as_bytes().as_slice()).bind(stack_ordinal)
        .bind(instance.as_ref().map(<[u8;16]>::as_slice)).fetch_one(&mut **tx).await?;
    if allowed {
        Ok(())
    } else {
        refuse(LoopMoveRefusal::Stale)
    }
}

pub(super) async fn recipient<C: ItemLoopContent>(
    tx: &mut Transaction<'_, Postgres>,
    character: CharacterId,
    world: [u8; 16],
    content: &C,
    target: Recipient<[u8; 16]>,
) -> LoopResult<LoopDestination> {
    let (id, pouch) = match target {
        Recipient::MainContainer => return Ok(LoopDestination::MainBackpack),
        Recipient::Container(id) => (id, false),
        Recipient::GoldPouch(id) => (id, true),
    };
    match loop_owner(tx, id).await? {
        Some((owner, _)) if owner == *character.as_bytes() => {}
        _ => return refuse(LoopMoveRefusal::Stale),
    }
    let Some((definition, _, _)) = lock_live_item(tx, id, world).await? else {
        return refuse(LoopMoveRefusal::Stale);
    };
    let is_pouch = definition.production_key == CUSTODY_ITEMS.pouch;
    if pouch {
        let inbox: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_item_character_inbox_locations WHERE item_instance_id=encode($1,'hex')::uuid AND character_id=encode($2,'hex')::uuid)")
            .bind(id.as_slice()).bind(character.as_bytes().as_slice()).fetch_one(&mut **tx).await?;
        if !inbox {
            return refuse(LoopMoveRefusal::NotSupported);
        }
    }
    if pouch != is_pouch
        || content
            .loop_facts(&definition)
            .and_then(|f| f.container_capacity)
            .is_none()
    {
        return refuse(LoopMoveRefusal::NotSupported);
    }
    Ok(LoopDestination::Container(id))
}

/// The receipt keeps the original wire binding for handle-bearing commands.
pub enum QuickLootInput<'a> {
    Legacy(QuickLootRequest),
    LegacyWire(QuickLootRequest, std::borrow::Cow<'a, [u8]>),
    Managed {
        command_type: u32,
        payload: &'a [u8],
        request: Option<QuickLootRequest>,
    },
}

impl QuickLootInput<'_> {
    /// Whether the command empties corpses and leaves the settings as they are.
    pub fn takes_loot(&self) -> bool {
        let request = match self {
            Self::Legacy(request) | Self::LegacyWire(request, _) => Some(*request),
            Self::Managed { request, .. } => *request,
        };
        request.is_some_and(|request| {
            matches!(
                request.action,
                QuickLootAction::Click | QuickLootAction::LootAll
            )
        })
    }

    pub fn needs_premium_decision(&self) -> bool {
        let request = match self {
            Self::Legacy(request) | Self::LegacyWire(request, _) => Some(*request),
            Self::Managed { request, .. } => *request,
        };
        request.is_some_and(|request| {
            requires_premium(request)
                || matches!(
                    request.action,
                    QuickLootAction::Click | QuickLootAction::LootAll
                )
        })
    }
}

fn requires_premium(request: QuickLootRequest) -> bool {
    match request.action {
        QuickLootAction::Assign | QuickLootAction::AssignLoot | QuickLootAction::UnassignLoot => {
            request.category.is_some()
        }
        QuickLootAction::AssignAllLoot
        | QuickLootAction::AssignObtain
        | QuickLootAction::AssignAllObtain
        | QuickLootAction::UnassignObtain
        | QuickLootAction::Distribute => true,
        _ => false,
    }
}

/// One manual command, retaining the input bytes' identity separately from Channel resolution.
pub struct QuickLootCommand<'a> {
    pub command: CommandRef,
    pub cell: [u8; 10],
    pub loop_map_revision: Option<String>,
    pub premium: bool,
    pub input: QuickLootInput<'a>,
    /// A click target may identify the corpse root or one item inside it.
    pub selected_corpse: Option<[u8; 16]>,
    /// Capability 757: report how many corpses the run committed a transfer from.
    pub include_committed_corpse_count: bool,
}

pub(in crate::durability) async fn read_quick_loot_receipt(
    tx: &mut sqlx::PgConnection,
    command: CommandRef,
    fence: CurrentCharacterItemFence,
    binding: &[u8],
    command_type: u32,
) -> std::result::Result<Option<std::result::Result<Vec<u8>, LoopMoveRefusal>>, DurabilityError> {
    let row = super::super::db::read_command_receipt(
        tx,
        "SELECT uuid_send(character_id) AS character, request, result, original_fence, command_type, wire_command_type, wire_request FROM game_quick_loot_receipts
         WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric",
        command,
        fence.character_id,
    ).await.map_err(super::super::command_replay::receipt_read_error)?;
    let Some((matches_character, row)) = row else {
        return Ok(None);
    };
    let read_error = |_| DurabilityError::Unavailable;
    let original: Option<Vec<u8>> = row.try_get("original_fence").map_err(read_error)?;
    let wire_type: Option<i32> = row.try_get("wire_command_type").map_err(read_error)?;
    let wire_payload: Option<Vec<u8>> = row.try_get("wire_request").map_err(read_error)?;
    let wire_matches = match (wire_type, wire_payload.as_deref()) {
        (Some(kind), Some(payload)) => {
            u32::try_from(kind).ok() == Some(command_type) && payload == binding
        }
        (None, None) => command_type != wire::COMMAND_TYPE_QUICK_LOOT_V2,
        _ => false,
    };
    Ok(Some(
        if matches_character
            && wire_matches
            && row
                .try_get::<Option<i64>, _>("command_type")
                .map_err(read_error)?
                == Some(i64::from(command_type))
            && row.try_get::<Vec<u8>, _>("request").map_err(read_error)? == binding
            && original.is_some_and(|stored| {
                stored == super::super::command_replay::encode_receipt_fence(fence)
            })
        {
            Ok(row.try_get("result").map_err(read_error)?)
        } else {
            Err(LoopMoveRefusal::Rejected)
        },
    ))
}

impl DurabilityRoot {
    /// Read the immutable Quick Loot result using the original command binding.
    pub async fn read_quick_loot_command_receipt(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        payload: Vec<u8>,
        command_type: u32,
    ) -> Result<Option<std::result::Result<Vec<u8>, LoopMoveRefusal>>, DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx =
                        super::super::db::begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_loop_command(&mut tx, command).await?;
                    let receipt =
                        read_quick_loot_receipt(&mut tx, command, fence, &payload, command_type)
                            .await?;
                    super::super::command_replay::finish_receipt_read(tx, deadline).await?;
                    Ok(receipt)
                })
            })
            .await
    }
}

fn quick_loot_binding(input: &QuickLootInput<'_>) -> Result<(u32, Vec<u8>), DurabilityError> {
    let legacy = wire::COMMAND_TYPE_QUICK_LOOT;
    match input {
        QuickLootInput::Legacy(request) => wire::encode_quick_loot_request(request)
            .map(|payload| (legacy, payload))
            .map_err(|_| DurabilityError::InvalidStoredState),
        QuickLootInput::LegacyWire(_, payload) => Ok((legacy, payload.to_vec())),
        QuickLootInput::Managed {
            command_type,
            payload,
            ..
        } => Ok((*command_type, payload.to_vec())),
    }
}

impl DurabilityRoot {
    /// Command 114: replay, settings and all accepted transfers share one fenced item transaction.
    pub async fn commit_quick_loot<C: ItemLoopContent>(
        &self,
        permit: &SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        content: &C,
        input: QuickLootCommand<'_>,
    ) -> std::result::Result<std::result::Result<Vec<u8>, wire::QuickLootRefusal>, DurabilityError>
    {
        let QuickLootCommand {
            command,
            cell,
            loop_map_revision,
            premium,
            input,
            selected_corpse,
            include_committed_corpse_count,
        } = input;
        if command.game_session_id() != fence.game_session_id {
            return Ok(Err(wire::QuickLootRefusal::Rejected));
        }
        let record = recovery
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        // Command 114 uses the managed path only for a Click resolved from an item handle.
        let item_click = matches!(
            input,
            QuickLootInput::Managed {
                command_type: wire::COMMAND_TYPE_QUICK_LOOT,
                ..
            }
        );
        let (command_type, encoded) = quick_loot_binding(&input)?;
        if matches!(
            command_type,
            wire::COMMAND_TYPE_QUICK_LOOT | wire::COMMAND_TYPE_QUICK_LOOT_V2
        ) && (encoded.is_empty() || encoded.len() > wire::MAX_QUICK_LOOT_REQUEST_BYTES)
        {
            return Ok(Err(wire::QuickLootRefusal::InvalidRequest));
        }
        let request = match input {
            QuickLootInput::Legacy(request) | QuickLootInput::LegacyWire(request, _) => {
                Some(request)
            }
            QuickLootInput::Managed { request, .. } => request,
        };
        let has_corpse = request.is_some_and(|request| {
            matches!(
                request.action,
                QuickLootAction::Click | QuickLootAction::LootAll
            ) && request.corpse.is_some()
        });
        if selected_corpse.is_some() != has_corpse {
            return Err(DurabilityError::InvalidStoredState);
        }
        let mut context = (permit, content);
        self.issue_ready_semantic_pass().await?.run_with_context(&mut context, move |holder, deadline, context| Box::pin(async move {
            let (permit, content) = *context;
            let mut tx = super::super::db::begin_semantic_transaction(holder, deadline).await?;
            if let Some(result) = read_quick_loot_receipt(&mut tx, command, fence, &encoded, command_type).await? {
                super::super::command_replay::finish_receipt_read(tx, deadline).await?;
                return Ok(result.map_err(wire_refusal));
            }
            permit.check_scope(fence.runtime_scope)?;
            assert_recovery_fence(&mut tx, &record).await?;
            lock_loop_command(&mut tx, command).await?;
            let (_, _, instance) = ground_scope_columns(fence.runtime_scope);
            if instance.is_some() {
                super::super::db::lock_admission_relations(&mut tx).await?;
                if !super::super::item_transfer::assert_activity_item_content(
                    &mut tx, &node, &fence, command, content.loop_content_digest(),
                ).await? {
                    tx.rollback().await?;
                    return Ok(Err(wire_refusal(LoopMoveRefusal::Rejected)));
                }
            } else if let Err(error) = assert_current_equipment_in_transaction(
                &mut tx, &record, &node, &fence, Some(command), content.loop_content_digest(),
            ).await {
                tx.rollback().await?;
                return match error {
                    EquipmentError::Rejected(_) => Ok(Err(wire::QuickLootRefusal::Stale)),
                    error => loop_error(error.into()).map(|reason| Err(wire_refusal(reason))),
                };
            }
            if let Some(result) = read_quick_loot_receipt(&mut tx, command, fence, &encoded, command_type).await? {
                super::super::command_replay::finish_receipt_read(tx, deadline).await?;
                return Ok(result.map_err(wire_refusal));
            }
            let Some(request) = request else {
                tx.rollback().await?;
                return Ok(Err(wire::QuickLootRefusal::Stale));
            };
            if requires_premium(request) && !premium {
                tx.rollback().await?;
                return Ok(Err(wire::QuickLootRefusal::PremiumRequired));
            }
            if instance.is_some() && !matches!(request.action, QuickLootAction::Click | QuickLootAction::LootAll) {
                tx.rollback().await?;
                return Ok(Err(wire_refusal(LoopMoveRefusal::Rejected)));
            }
            let attempt: LoopResult<Vec<u8>> = async {
                let world = *fence.runtime_scope.world_id().as_bytes();
                let mut settings = settings_owner::load(&mut tx, fence.character_id.as_bytes()).await?;
                if matches!(request.action,QuickLootAction::FilterAdd | QuickLootAction::FilterRemove | QuickLootAction::FilterClear | QuickLootAction::FilterSelect) {
                    let mode=request.filter_mode.ok_or(LoopError::Refused(LoopMoveRefusal::Rejected))?;
                    settings.accept_only=mode==wire::QuickLootFilterMode::Accept;
                    let key=if let Some(reference)=request.filter_definition_ref {
                        let definition=content.loop_definition(reference).ok_or(LoopError::Refused(LoopMoveRefusal::Rejected))?;
                        content.loop_facts(&definition).ok_or(LoopError::Refused(LoopMoveRefusal::Rejected))?;
                        Some(definition.production_key)
                    } else {None};
                    if let Some(key) = key {
                        if !settings_owner::edit_filter_in_transaction(&mut tx,fence.character_id,settings,&key,
                            request.action==QuickLootAction::FilterAdd).await? {
                            return refuse(LoopMoveRefusal::NoRoom);
                        }
                    } else {
                        let accepted=settings.accept_only;
                        let revision:String=sqlx::query_scalar("SELECT character_revision::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid").bind(fence.character_id.as_bytes().as_slice()).fetch_one(&mut *tx).await?;
                        settings_owner::store(&mut tx,fence.character_id,revision.parse().map_err(|_|DurabilityError::InvalidStoredState)?,settings).await?;
                        if request.action==QuickLootAction::FilterClear {
                            sqlx::query("DELETE FROM game_character_quick_loot_filters WHERE character_id=encode($1,'hex')::uuid AND accepted=$2")
                                .bind(fence.character_id.as_bytes().as_slice()).bind(accepted).execute(&mut *tx).await?;
                        }
                    }
                    return Ok(Vec::new());
                }
                if !matches!(request.action, QuickLootAction::Click | QuickLootAction::LootAll) {
                    match request.action {
                        QuickLootAction::ReviewDestinations => {
                            let obtain = settings_owner::load_obtain(&mut tx, fence.character_id.as_bytes()).await?;
                            let loot = std::iter::once((None, settings.unassigned_target))
                                .chain(settings.category_targets.into_iter().map(|(key, target)| (Some(key), target)));
                            let projection = QuickLootDestinations {
                                loot: loot.map(destination_row).collect(),
                                obtain: obtain.into_iter().map(destination_row).collect(),
                                fallback_to_main: settings.fallback_to_main,
                            };
                            return wire::encode_quick_loot_destinations(&projection)
                                .map_err(|_| DurabilityError::InvalidStoredState.into());
                        }
                        QuickLootAction::Assign | QuickLootAction::AssignLoot | QuickLootAction::AssignAllLoot | QuickLootAction::UnassignLoot => {
                            let target = if request.action == QuickLootAction::UnassignLoot {
                                None
                            } else {
                                let target = match (request.recipient, request.recipient_id) {
                                    (Some(QuickLootRecipient::GoldPouch), None)
                                        if command_type == wire::COMMAND_TYPE_QUICK_LOOT_V2 =>
                                    {
                                        Recipient::GoldPouch(owned_inbox_pouch(&mut tx, fence.character_id, world).await?)
                                    }
                                    (Some(QuickLootRecipient::GoldPouch), Some(id))
                                        if command_type != wire::COMMAND_TYPE_QUICK_LOOT_V2 =>
                                    {
                                        Recipient::GoldPouch(resolve_inbox_pouch(&mut tx, &fence, id).await?)
                                    }
                                    _ => assignment(request)?,
                                };
                                recipient(&mut tx, fence.character_id, world, content, target).await?;
                                settings.fallback_to_main = request.fallback_to_main;
                                Some(target)
                            };
                            match (request.action, request.category, target) {
                                (QuickLootAction::AssignAllLoot, _, Some(target)) => {
                                    settings.unassigned_target = target;
                                    for key in QuickLootCategory::ALL {
                                        settings.category_targets.insert(category(key), target);
                                    }
                                }
                                (_, Some(key), Some(target)) => {
                                    settings.category_targets.insert(category(key), target);
                                }
                                (_, Some(key), None) => {
                                    settings.category_targets.remove(&category(key));
                                }
                                (_, None, target) => {
                                    settings.unassigned_target = target.unwrap_or(Recipient::MainContainer);
                                }
                            }
                            let next: String = sqlx::query_scalar("SELECT character_revision::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
                                .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&mut *tx).await?;
                            let next = next.parse().map_err(|_| DurabilityError::InvalidStoredState)?;
                            settings_owner::store(&mut tx, fence.character_id, next, settings).await?;
                            return Ok(Vec::new());
                        }
                        QuickLootAction::AssignObtain | QuickLootAction::AssignAllObtain | QuickLootAction::UnassignObtain => {
                            let target = if request.action == QuickLootAction::UnassignObtain {
                                None
                            } else {
                                let target = assignment(request)?;
                                recipient(&mut tx, fence.character_id, world, content, target).await?;
                                Some(target)
                            };
                            let categories = if request.action == QuickLootAction::AssignAllObtain {
                                std::iter::once(None).chain(QuickLootCategory::ALL.map(|key| Some(category(key)))).collect()
                            } else {
                                vec![request.category.map(category)]
                            };
                            for key in categories {
                                settings_owner::set_obtain(&mut tx, fence.character_id.as_bytes(), key, target).await?;
                            }
                            return Ok(Vec::new());
                        }
                        QuickLootAction::Distribute => {
                            let source = request.corpse.ok_or(LoopError::Refused(LoopMoveRefusal::Stale))?;
                            let mut context = (&mut tx, permit, &record, &node, &fence, command, content);
                            let items = distribute(&mut context, source).await?;
                            let result = QuickLootResult {
                                items,
                                committed_corpse_count: include_committed_corpse_count.then_some(0),
                            };
                            return wire::encode_quick_loot_result(&result)
                                .map_err(|_| DurabilityError::InvalidStoredState.into());
                        }
                        _ => return refuse(LoopMoveRefusal::Rejected),
                    }
                }
                let run = LootRun {
                    action: request.action,
                    cell,
                    loop_map_revision: loop_map_revision.as_deref(),
                    premium,
                    selected_corpse: if item_click { request.corpse } else { selected_corpse },
                    item_click,
                    include_committed_corpse_count,
                    shown: None,
                };
                let mut context = (&mut tx, permit, &record, &node, &fence, command, content);
                loot_corpses(&mut context, &run, &settings).await
            }.await;
            match attempt {
                Ok(result) => {
                    insert_quick_loot_receipt(&mut tx, command, fence, (command_type, &encoded), &result).await?;
                    super::super::db::commit_semantic_transaction(tx, deadline).await?;
                    Ok(Ok(result))
                }
                Err(error) => { tx.rollback().await?; loop_error(error).map(|reason| Err(wire_refusal(reason))) },
            }
        })).await
    }
}

/// What one Click or Loot All takes, and from where.
pub(super) struct LootRun<'a> {
    pub(super) action: QuickLootAction,
    pub(super) cell: [u8; 10],
    pub(super) loop_map_revision: Option<&'a str>,
    pub(super) premium: bool,
    /// The corpse that the command names, or one item inside it.
    pub(super) selected_corpse: Option<[u8; 16]>,
    pub(super) item_click: bool,
    pub(super) include_committed_corpse_count: bool,
    /// The corpses the player was shown to loot, when memory answered. No other one is opened.
    pub(super) shown: Option<&'a [[u8; 16]]>,
}

/// The moves out of one corpse that `settings` ask for.
pub(super) fn corpse_plan<C: ItemLoopContent>(
    content: &C,
    settings: &settings_owner::DurableQuickLootSettings,
    (action, premium, selected): (QuickLootAction, bool, bool),
    (corpse, allowed): ([u8; 16], bool),
    entries: &[([u8; 16], TypedDefinitionRef)],
) -> ManualLootPlan<[u8; 16]> {
    let policy = LootSettings {
        category_targets: settings.category_targets.clone(),
        unassigned_target: settings.unassigned_target,
        fallback_to_main: settings.fallback_to_main,
    };
    let items = entries
        .iter()
        .map(|(item, definition)| LootItem {
            key: *item,
            category: preferred_category(content, definition, |category| {
                settings.category_targets.contains_key(&category)
            }),
            is_coin: is_loot_coin(definition),
            allowed_by_filter: if settings.accept_only {
                settings.accepted_items.contains(&definition.production_key)
            } else {
                !settings.skipped_items.contains(&definition.production_key)
            },
        })
        .collect();
    let mode = if action == QuickLootAction::Click {
        ManualLootMode::Click
    } else {
        ManualLootMode::AllNearby
    };
    plan_manual_loot(
        mode,
        selected.then_some(corpse),
        premium,
        &policy,
        &[Corpse {
            key: corpse,
            distance: 0,
            age_millis: 0,
            top_damage_or_party: allowed,
            items,
        }],
    )
}

/// Move what `run` takes, and return the result as the client gets it. The caller holds the
/// fences and the lock of the command, and stores the result as the receipt.
pub(super) async fn loot_corpses<C: ItemLoopContent>(
    context: &mut BatchContext<'_, '_, C>,
    run: &LootRun<'_>,
    settings: &settings_owner::DurableQuickLootSettings,
) -> LoopResult<Vec<u8>> {
    let (tx, permit, record, node, fence, command, content) = context;
    let world = *fence.runtime_scope.world_id().as_bytes();
    let (_, channel, instance) = ground_scope_columns(fence.runtime_scope);
    // A bounded tile query, ordered before LIMIT so distant corpses cannot mask nearby ones.
    let x = i32::from_be_bytes(
        run.cell[0..4]
            .try_into()
            .map_err(|_| DurabilityError::InvalidStoredState)?,
    );
    let y = i32::from_be_bytes(
        run.cell[4..8]
            .try_into()
            .map_err(|_| DurabilityError::InvalidStoredState)?,
    );
    let mut cells = Vec::new();
    let mut loop_cells = Vec::new();
    let loop_floor = i16::from_be_bytes([run.cell[8], run.cell[9]]).checked_neg();
    for dx in -1_i32..=1 {
        for dy in -1_i32..=1 {
            if let (Some(x), Some(y)) = (x.checked_add(dx), y.checked_add(dy)) {
                cells.push(
                    [
                        x.to_be_bytes().as_slice(),
                        y.to_be_bytes().as_slice(),
                        &run.cell[8..10],
                    ]
                    .concat(),
                );
                if let Some(floor) = loop_floor {
                    loop_cells.push(
                        [
                            x.to_be_bytes().as_slice(),
                            y.to_be_bytes().as_slice(),
                            floor.to_be_bytes().as_slice(),
                        ]
                        .concat(),
                    );
                }
            }
        }
    }
    // The activation is locked by the equipment fence. A new Ground insertion
    // gets a unique stack ordinal, so each transfer can recheck this exact placement.
    let corpses=sqlx::query("SELECT i.item_instance_id::text,g.spatial_position,g.stack_ordinal,
            CASE WHEN r.loot_table_family='PlayerDeath' THEN true
   WHEN r.corpse_top_damage_character_id IS NULL THEN
              EXISTS(SELECT 1 FROM game_item_corpse_container_entries e
                WHERE e.parent_item_instance_id=i.item_instance_id
                  AND game_bakragore_corpse_loot_proven(i.item_instance_id,e.item_instance_id))
            ELSE g.scope_kind=1 AND (floor(extract(epoch FROM clock_timestamp())*1000)::bigint >= r.materialized_at + 10000
              OR r.corpse_top_damage_character_id=encode($7,'hex')::uuid
              OR EXISTS(SELECT 1 FROM game_party_members a JOIN game_party_members b USING(party_id)
                        WHERE a.character_id=r.corpse_top_damage_character_id AND b.character_id=encode($7,'hex')::uuid))
            END AS loot_allowed
        FROM game_item_ground_locations g JOIN game_item_instances i USING(item_instance_id)
        JOIN game_item_mint_receipts r USING(item_instance_id)
        LEFT JOIN LATERAL (SELECT server_artifact_digest,frame_binding_digest FROM game_content_activations
                    WHERE world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid
                    ORDER BY activation_sequence DESC LIMIT 1) pin ON true
        WHERE g.world_id=encode($1,'hex')::uuid
          AND (g.channel_id=encode($2,'hex')::uuid OR g.instance_id=encode($11,'hex')::uuid)
          AND g.stack_ordinal IS NOT NULL AND (g.spatial_position=ANY($3) OR g.spatial_position=ANY($8))
          AND CASE WHEN g.scope_kind=2 THEN r.corpse_top_damage_character_id IS NULL
                      AND g.spatial_position=ANY($3) AND g.runtime_scope_ownership_generation=$4::text::numeric
                   WHEN pin.server_artifact_digest IS NULL THEN false
                   WHEN $9::text IS NULL THEN g.runtime_scope_ownership_generation=$4::text::numeric
                      AND g.spatial_position=ANY($3) AND NOT game_ordinary_corpse_loop_ground(g.item_instance_id)
                   ELSE g.content_revision='sha256:'||encode(pin.server_artifact_digest,'hex')
                      AND game_elemental_placement_frame_matches(g.world_id,$9,g.native_room_placement_context,pin.frame_binding_digest)
                      AND ((g.map_revision=$9 AND g.spatial_position=ANY($8))
                        OR (g.map_revision='sha256:'||encode(sha256(convert_to($9,'UTF8')),'hex')
                            AND g.spatial_position=ANY($3))) END
          AND (g.runtime_scope_ownership_generation=$4::text::numeric
            OR game_dragged_rat_ground_current(i.item_instance_id,g.world_id,g.channel_id,$4::text::numeric,g.stack_ordinal)
            OR (g.runtime_scope_ownership_generation<$4::text::numeric
              AND (game_ordinary_corpse_loop_ground(g.item_instance_id) OR game_ordinary_corpse_drag_source(g.item_instance_id))))
          AND i.lifecycle=1 AND r.loot_purpose_key='CORPSE_MATERIALIZATION' AND r.draw_ordinal=0
          AND ($5::bytea IS NULL OR i.item_instance_id=COALESCE(
              (SELECT corpse FROM game_corpse_loot_origin(encode($5,'hex')::uuid,encode($1,'hex')::uuid)),
              CASE WHEN NOT $10::boolean THEN encode($5,'hex')::uuid END))
          AND (r.loot_table_family<>'PlayerDeath' OR ($12::boolean AND $5::bytea IS NOT NULL))
          AND ($13::bytea[] IS NULL OR uuid_send(i.item_instance_id)=ANY($13))
        ORDER BY i.item_instance_id LIMIT $6 FOR UPDATE OF i")
        .bind(world.as_slice()).bind(channel.as_ref().map(<[u8;16]>::as_slice)).bind(cells).bind(fence.scope_ownership_generation.get().to_string())
        .bind(run.selected_corpse.as_ref().map(<[u8;16]>::as_slice)).bind(MAX_NEARBY_CORPSES as i64).bind(fence.character_id.as_bytes().as_slice()).bind(loop_cells).bind(run.loop_map_revision).bind(run.item_click)
        .bind(instance.as_ref().map(<[u8;16]>::as_slice))
        // Nearby Quick Loot never empties a player's body; only an explicit
        // click on that corpse does.
        .bind(run.action == QuickLootAction::Click)
        .bind(run.shown.map(|ids| ids.iter().map(|id| id.to_vec()).collect::<Vec<_>>()))
        .fetch_all(&mut ***tx).await?;
    let mut result = QuickLootResult {
        items: Vec::new(),
        committed_corpse_count: run.include_committed_corpse_count.then_some(0),
    };
    for corpse in corpses {
        let corpse_id = uuid_text(corpse.try_get("item_instance_id")?)?;
        let stack_ordinal: i64 = corpse.try_get("stack_ordinal")?;
        let corpse_cell: [u8; 10] = corpse
            .try_get::<Vec<u8>, _>("spatial_position")?
            .try_into()
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        let entries = match run.selected_corpse {
            Some(item) if item != corpse_id => {
                selected_corpse_entry(tx, world, corpse_id, item).await?
            }
            _ => {
                corpse_entries(
                    tx,
                    corpse_id,
                    MAX_TRANSFERS_PER_COMMAND - result.items.len(),
                )
                .await?
            }
        };
        let allowed: bool = corpse.try_get("loot_allowed")?;
        let policy = (run.action, run.premium, run.selected_corpse.is_some());
        let plan = corpse_plan(*content, settings, policy, (corpse_id, allowed), &entries);
        let base_ordinal = result.items.len();
        let source = MoveSource::Corpse {
            id: corpse_id,
            cell: corpse_cell,
            stack_ordinal,
        };
        let mut move_context = (
            &mut **tx,
            *permit,
            *record,
            *node,
            *fence,
            *command,
            *content,
            &entries,
            settings,
            source,
            base_ordinal,
        );
        let execution = execute_bounded_plan(&plan, &mut move_context, |context, move_| {
            Box::pin(async move {
                let (
                    tx,
                    permit,
                    record,
                    node,
                    fence,
                    command,
                    content,
                    entries,
                    settings,
                    source,
                    base_ordinal,
                ) = context;
                let (index, (_, definition)) = entries
                    .iter()
                    .enumerate()
                    .find(|(_, (item, _))| *item == move_.item)
                    .ok_or(DurabilityError::InvalidStoredState)?;
                let context = MoveContext {
                    source: *source,
                    ordinal: i16::try_from(*base_ordinal + index + 1)
                        .map_err(|_| DurabilityError::InvalidStoredState)?,
                };
                let accepted = attempt_move(
                    tx,
                    permit,
                    record,
                    node,
                    fence,
                    *command,
                    *content,
                    context,
                    move_.item,
                    definition,
                    move_.recipient,
                    settings.fallback_to_main,
                )
                .await?;
                Ok::<_, LoopError>(if accepted {
                    TransferCommit::Committed
                } else {
                    TransferCommit::Refused
                })
            })
        })
        .await?;
        if !execution.accepted.is_empty()
            && let Some(count) = &mut result.committed_corpse_count
        {
            *count = count.saturating_add(1);
        }
        for (item, _) in entries {
            result.items.push(QuickLootItemResult {
                item,
                accepted: execution.accepted.iter().any(|m| m.item == item),
            });
        }
        if result.items.len() == MAX_TRANSFERS_PER_COMMAND {
            break;
        }
    }
    if run.item_click && result.items.is_empty() {
        return refuse(LoopMoveRefusal::Stale);
    }
    wire::encode_quick_loot_result(&result).map_err(|_| DurabilityError::InvalidStoredState.into())
}

/// The immutable result of a command, under the fence it was asked with.
pub(super) async fn insert_quick_loot_receipt(
    tx: &mut Transaction<'_, Postgres>,
    command: CommandRef,
    fence: CurrentCharacterItemFence,
    (command_type, encoded): (u32, &[u8]),
    result: &[u8],
) -> Result<(), DurabilityError> {
    let wire_type = match command_type {
        wire::COMMAND_TYPE_QUICK_LOOT | wire::COMMAND_TYPE_QUICK_LOOT_V2 => {
            Some(command_type as i32)
        }
        _ => None,
    };
    sqlx::query("INSERT INTO game_quick_loot_receipts(game_session_id,command_id,character_id,request,result,original_fence,command_type,wire_command_type,wire_request) VALUES(encode($1,'hex')::uuid,$2::text::numeric,encode($3,'hex')::uuid,$4,$5,$6,$7,$8,$9)")
        .bind(command.game_session_id().as_bytes().as_slice())
        .bind(command.command_id().get().to_string())
        .bind(fence.character_id.as_bytes().as_slice())
        .bind(encoded)
        .bind(result)
        .bind(super::super::command_replay::encode_receipt_fence(fence))
        .bind(i64::from(command_type))
        .bind(wire_type)
        .bind(wire_type.map(|_| encoded))
        .execute(&mut **tx)
        .await?;
    Ok(())
}

// Look up the exact selected item, independently of the bulk traversal budget.
async fn selected_corpse_entry(
    tx: &mut Transaction<'_, Postgres>,
    world: [u8; 16],
    corpse: [u8; 16],
    item: [u8; 16],
) -> LoopResult<Vec<([u8; 16], TypedDefinitionRef)>> {
    let row = sqlx::query(
        "SELECT i.definition_family, i.definition_production_key, i.definition_revision_ref
           FROM game_item_instances i
          WHERE i.item_instance_id=encode($1,'hex')::uuid
            AND i.world_id=encode($2,'hex')::uuid AND i.lifecycle=1
            AND encode($3,'hex')::uuid=(SELECT corpse FROM game_corpse_loot_origin(i.item_instance_id,i.world_id))
          FOR UPDATE OF i",
    )
    .bind(item.as_slice())
    .bind(world.as_slice())
    .bind(corpse.as_slice())
    .fetch_optional(&mut **tx)
    .await?;
    row.into_iter()
        .map(|row| Ok((item, definition_of(&row)?)))
        .collect()
}

// Use the kill-loot custody layout and its eight-level bound. Process each bag's
// contents before the bag while preserving ascending placement order among siblings.
async fn corpse_entries(
    tx: &mut Transaction<'_, Postgres>,
    corpse: [u8; 16],
    remaining: usize,
) -> LoopResult<Vec<([u8; 16], TypedDefinitionRef)>> {
    let rows = sqlx::query(
        "SELECT i.item_instance_id::text, i.definition_family, i.definition_production_key, i.definition_revision_ref
           FROM game_corpse_loot_postorder(encode($1,'hex')::uuid,$2) loot
           JOIN game_item_instances i ON i.item_instance_id=loot.item AND i.lifecycle=1
          ORDER BY loot.visit_ordinal FOR UPDATE OF i",
    )
    .bind(corpse.as_slice())
    .bind(i32::try_from(remaining).map_err(|_| DurabilityError::InvalidStoredState)?)
    .fetch_all(&mut **tx)
    .await?;
    rows.into_iter()
        .map(|row| {
            Ok((
                uuid_text(row.try_get("item_instance_id")?)?,
                definition_of(&row)?,
            ))
        })
        .collect()
}

fn assignment(request: QuickLootRequest) -> LoopResult<Recipient<[u8; 16]>> {
    match (request.recipient, request.recipient_id) {
        (Some(QuickLootRecipient::MainContainer), None) => Ok(Recipient::MainContainer),
        (Some(QuickLootRecipient::Container), Some(id)) => Ok(Recipient::Container(id)),
        (Some(QuickLootRecipient::GoldPouch), Some(id)) => Ok(Recipient::GoldPouch(id)),
        _ => refuse(LoopMoveRefusal::Rejected),
    }
}

async fn owned_inbox_pouch(
    tx: &mut Transaction<'_, Postgres>,
    character: CharacterId,
    world: [u8; 16],
) -> LoopResult<[u8; 16]> {
    let pouches: Vec<sqlx::types::Uuid> = sqlx::query_scalar(
        "SELECT l.item_instance_id
         FROM game_item_character_inbox_locations l JOIN game_item_instances i USING(item_instance_id,world_id)
         WHERE l.character_id=$1 AND l.world_id=$2 AND i.lifecycle=1
           AND i.definition_family='Item' AND i.definition_production_key=$3
         LIMIT 2",
    )
    .bind(sqlx::types::Uuid::from_bytes(*character.as_bytes()))
    .bind(sqlx::types::Uuid::from_bytes(world))
    .bind(crate::durability::item_loop_move::CUSTODY_ITEMS.pouch).fetch_all(&mut **tx)
    .await?;
    let [pouch] = pouches.as_slice() else {
        return refuse(LoopMoveRefusal::Stale);
    };
    Ok(*pouch.as_bytes())
}

/// A Gold Pouch the Store delivered to the Inbox may be named by its fulfilment ID, which the
/// client sees before the item is ever projected. Exact item IDs keep their meaning; only a
/// distinct fulfilment ID of this character's committed, unconflicted Store delivery resolves.
async fn resolve_inbox_pouch(
    tx: &mut Transaction<'_, Postgres>,
    fence: &CurrentCharacterItemFence,
    id: [u8; 16],
) -> LoopResult<[u8; 16]> {
    let supplied = sqlx::types::Uuid::from_bytes(id);
    let candidates: Vec<sqlx::types::Uuid> = sqlx::query_scalar(
        "SELECT r.item_instance_id
         FROM game_character_roots c
         JOIN store_delivery_receipts r
           ON r.account_id=c.account_id AND r.character_id=c.character_id
         JOIN game_item_character_inbox_locations x
           ON x.item_instance_id=r.item_instance_id
           AND x.character_id=r.character_id AND x.world_id=r.world_id
         WHERE c.character_id=$1 AND r.world_id=$2 AND r.fulfilment_unit_id=$3
           AND r.item_instance_id IS NOT NULL
           AND NOT EXISTS (SELECT 1 FROM game_item_instances WHERE item_instance_id=$4)
           AND NOT EXISTS (
               SELECT 1 FROM game_store_restore_conflicts f
               WHERE f.delivery_operation_id=r.operation_id OR f.operation_id=r.operation_id
           )
         LIMIT 2",
    )
    .bind(sqlx::types::Uuid::from_bytes(
        *fence.character_id.as_bytes(),
    ))
    .bind(sqlx::types::Uuid::from_bytes(
        *fence.runtime_scope.world_id().as_bytes(),
    ))
    .bind(supplied.to_string())
    .bind(supplied)
    .fetch_all(&mut **tx)
    .await?;
    match candidates.as_slice() {
        [] => Ok(id),
        [item] => Ok(*item.as_bytes()),
        _ => refuse(LoopMoveRefusal::Rejected),
    }
}

fn destination_row(
    (category, target): (Option<LootCategory>, Recipient<[u8; 16]>),
) -> QuickLootDestination {
    let category = category.map(|key| QuickLootCategory::ALL[key as usize]);
    let (recipient, recipient_id) = match target {
        Recipient::MainContainer => (QuickLootRecipient::MainContainer, None),
        Recipient::Container(id) => (QuickLootRecipient::Container, Some(id)),
        Recipient::GoldPouch(id) => (QuickLootRecipient::GoldPouch, Some(id)),
    };
    QuickLootDestination {
        category,
        recipient,
        recipient_id,
    }
}

pub(in super::super) fn preferred_category<C: ItemLoopContent>(
    content: &C,
    definition: &TypedDefinitionRef,
    assigned: impl FnOnce(LootCategory) -> bool,
) -> LootCategory {
    content
        .managed_item_category(definition)
        .filter(|&category| assigned(category))
        .unwrap_or_else(|| content.loot_category(definition))
}

type BatchContext<'a, 'tx, C> = (
    &'a mut Transaction<'tx, Postgres>,
    &'a SpellLanePermit,
    &'a crate::character_recovery_fence::CharacterRecoveryFenceV1,
    &'a NodeIncarnationProof,
    &'a CurrentCharacterItemFence,
    CommandRef,
    &'a C,
);

async fn distribute<C: ItemLoopContent>(
    context: &mut BatchContext<'_, '_, C>,
    source: [u8; 16],
) -> LoopResult<Vec<QuickLootItemResult>> {
    let (tx, permit, record, node, fence, command, content) = context;
    let world = *fence.runtime_scope.world_id().as_bytes();
    recipient(
        tx,
        fence.character_id,
        world,
        *content,
        Recipient::Container(source),
    )
    .await?;
    let targets = settings_owner::load_obtain(tx, fence.character_id.as_bytes()).await?;
    let rows = sqlx::query(
        "SELECT i.item_instance_id::text, i.definition_family, i.definition_production_key,
                i.definition_revision_ref
         FROM (
            SELECT item_instance_id, placement_ordinal FROM game_item_container_entries
            WHERE parent_item_instance_id=encode($1,'hex')::uuid
            UNION ALL
            SELECT item_instance_id, placement_ordinal FROM game_item_nested_entries
            WHERE parent_item_instance_id=encode($1,'hex')::uuid
         ) e JOIN game_item_instances i USING (item_instance_id)
         WHERE i.lifecycle=1 AND i.world_id=encode($2,'hex')::uuid
         ORDER BY e.placement_ordinal, i.item_instance_id LIMIT $3 FOR UPDATE OF i",
    )
    .bind(source.as_slice())
    .bind(world.as_slice())
    .bind(MAX_TRANSFERS_PER_COMMAND as i64)
    .fetch_all(&mut ***tx)
    .await?;
    let mut items = Vec::with_capacity(rows.len());
    for (index, row) in rows.iter().enumerate() {
        let item = uuid_text(row.try_get("item_instance_id")?)?;
        let definition = definition_of(row)?;
        let category = preferred_category(*content, &definition, |category| {
            targets.contains_key(&Some(category))
        });
        let target = targets.get(&Some(category)).or_else(|| targets.get(&None));
        let accepted = if let Some(&target) = target {
            let context = MoveContext {
                source: MoveSource::Carried(source),
                ordinal: i16::try_from(index + 1)
                    .map_err(|_| DurabilityError::InvalidStoredState)?,
            };
            attempt_move(
                tx,
                permit,
                record,
                node,
                fence,
                *command,
                *content,
                context,
                item,
                &definition,
                target,
                false,
            )
            .await?
        } else {
            false
        };
        items.push(QuickLootItemResult { item, accepted });
    }
    Ok(items)
}

#[allow(clippy::too_many_arguments)]
async fn attempt_move<C: ItemLoopContent>(
    tx: &mut Transaction<'_, Postgres>,
    permit: &SpellLanePermit,
    record: &crate::character_recovery_fence::CharacterRecoveryFenceV1,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    command: CommandRef,
    content: &C,
    context: MoveContext,
    item: [u8; 16],
    definition: &TypedDefinitionRef,
    target: Recipient<[u8; 16]>,
    fallback_to_main: bool,
) -> LoopResult<bool> {
    let mut targets = vec![target];
    if fallback_to_main && target != Recipient::MainContainer {
        targets.push(Recipient::MainContainer);
    }
    for target in targets {
        sqlx::query("SAVEPOINT quick_loot_item")
            .execute(&mut **tx)
            .await?;
        let attempt: LoopResult<()> = async {
            if matches!(target, Recipient::GoldPouch(_)) && !is_loot_coin(definition) {
                return refuse(LoopMoveRefusal::NotSupported);
            }
            let destination = recipient(
                tx,
                fence.character_id,
                *fence.runtime_scope.world_id().as_bytes(),
                content,
                target,
            )
            .await?;
            if let MoveSource::Carried(source) = context.source {
                let destination_id = match destination {
                    LoopDestination::Container(id) => Some(id),
                    LoopDestination::MainBackpack => load_slot(tx, fence.character_id)
                        .await?
                        .map(|slot| slot.item_instance_id),
                    LoopDestination::Ground(_) => None,
                };
                if destination_id == Some(source) {
                    return refuse(LoopMoveRefusal::NotSupported);
                }
            }
            let request = LoopMoveRequest {
                item,
                count: None,
                pickup_cell: None,
                destination,
            };
            let intent = intent_bytes(fence.character_id, &request)?;
            apply_loop_move(
                tx,
                permit,
                record,
                node,
                fence,
                command,
                content,
                &request,
                &intent,
                None,
                Some(MoveBatch::QuickLoot(context)),
                None,
                None,
            )
            .await?;
            // Each child proves its exact before/after state before a later child may top it up.
            sqlx::query("SET CONSTRAINTS game_item_loop_line_proven IMMEDIATE")
                .execute(&mut **tx)
                .await?;
            sqlx::query("SET CONSTRAINTS game_item_loop_line_proven DEFERRED")
                .execute(&mut **tx)
                .await?;
            Ok(())
        }
        .await;
        match attempt {
            Ok(()) => {
                sqlx::query("RELEASE SAVEPOINT quick_loot_item")
                    .execute(&mut **tx)
                    .await?;
                return Ok(true);
            }
            Err(LoopError::Refused(_)) => {}
            Err(error) => return Err(error),
        }
        sqlx::query("ROLLBACK TO SAVEPOINT quick_loot_item")
            .execute(&mut **tx)
            .await?;
        sqlx::query("RELEASE SAVEPOINT quick_loot_item")
            .execute(&mut **tx)
            .await?;
    }
    Ok(false)
}

// An unlimited pouch needs at most one receiver row; its slot count is never a gameplay limit.
pub(super) async fn pouch_receiver(
    tx: &mut Transaction<'_, Postgres>,
    parent: [u8; 16],
    definition: &TypedDefinitionRef,
) -> LoopResult<Vec<BackpackEntry>> {
    let rows=sqlx::query("SELECT i.item_instance_id::text,i.definition_family,i.definition_production_key,i.definition_revision_ref,i.quantity,n.placement_ordinal::text FROM game_item_nested_entries n JOIN game_item_instances i USING(item_instance_id) WHERE n.parent_item_instance_id=encode($1,'hex')::uuid AND i.definition_family=$2 AND i.definition_production_key=$3 AND i.definition_revision_ref=$4 AND i.quantity<100 ORDER BY n.placement_ordinal DESC LIMIT 1 FOR UPDATE OF i")
        .bind(parent.as_slice()).bind(&definition.family).bind(&definition.production_key).bind(&definition.revision_ref).fetch_all(&mut **tx).await?;
    rows.into_iter()
        .map(|row| {
            Ok(BackpackEntry {
                item: InventoryItem {
                    item_instance_id: uuid_text(row.try_get("item_instance_id")?)?,
                    definition: definition_of(&row)?,
                    quantity: stored_u32(row.try_get("quantity")?)?,
                },
                placement_ordinal: stored_u64(row.try_get("placement_ordinal")?)?,
            })
        })
        .collect()
}

// Unlimited pouch rows are aggregated into at most three definition groups.
pub(in super::super) async fn pouch_weight(
    tx: &mut Transaction<'_, Postgres>,
    character: CharacterId,
    world: [u8; 16],
    weights: &dyn ItemWeightLookup,
) -> std::result::Result<std::result::Result<u64, ItemWeightRefused>, DurabilityError> {
    let rows=sqlx::query("SELECT i.definition_family,i.definition_production_key,i.definition_revision_ref,sum(i.quantity)::text AS quantity FROM game_item_character_inbox_locations p JOIN game_item_instances pouch ON pouch.item_instance_id=p.item_instance_id JOIN game_item_nested_entries n ON n.parent_item_instance_id=p.item_instance_id JOIN game_item_instances i ON i.item_instance_id=n.item_instance_id WHERE p.character_id=encode($1,'hex')::uuid AND p.world_id=encode($2,'hex')::uuid AND pouch.definition_production_key=$3 GROUP BY i.definition_family,i.definition_production_key,i.definition_revision_ref LIMIT 4")
        .bind(character.as_bytes().as_slice()).bind(world.as_slice()).bind(crate::durability::item_loop_move::CUSTODY_ITEMS.pouch).fetch_all(&mut **tx).await?;
    if rows.len() > 3 {
        return Err(DurabilityError::InvalidStoredState);
    }
    let mut total = 0_u64;
    for row in rows {
        let definition = TypedDefinitionRef {
            family: row.try_get("definition_family")?,
            production_key: row.try_get("definition_production_key")?,
            revision_ref: row.try_get("definition_revision_ref")?,
        };
        if !is_loot_coin(&definition) {
            return Err(DurabilityError::InvalidStoredState);
        }
        let quantity: u64 = row
            .try_get::<String, _>("quantity")?
            .parse()
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        let unit = match weights.weight_of(&definition) {
            Ok(v) => v,
            Err(e) => return Ok(Err(e)),
        };
        total = total
            .checked_add(
                quantity
                    .checked_mul(u64::from(unit))
                    .ok_or(DurabilityError::InvalidStoredState)?,
            )
            .ok_or(DurabilityError::InvalidStoredState)?;
    }
    Ok(Ok(total))
}
