//! Explicit candidate parameter caster on the actual Channel/Character owners.
//! The original normalized v2 intent and private result survive unknown COMMIT.

use crate::ability::{AbilityOccurrence, RevisionSet};
use crate::content::QualifiedNativeEntryRoom;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::character_build::BuildOccurrence;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::spell_items_abi::{SourceCasterOrigin, SpellItemTransactionRequest};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::{DurabilityError, spell_item_transaction as items};
use crate::foundation::{
    ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId, MovementLocalPosition,
};
use crate::gameplay_transport::actor_spell::native_combat_cast::{
    NativeCastDispatch, ParkedMarker, ParkedMarkerKind,
};
use crate::gameplay_transport::actor_spell::owner_commit::stage_player_batch;
use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use crate::spell::cast::prepare_native_callback_owner_cast_with_caster;
use crate::spell::combat_batch::OwnerCombatBatch;
use crate::spell::harmony::HarmonyMultiplier;
use crate::spell::native_house_movement::{HouseList, HouseMovementPlan};
use crate::spell::owned_cast_facts::OwnedCastFacts;
use crate::spell::{Execution, OperationalCastFacts, SpellDefinition};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::parameter_cast::{
    ParameterInstallation, PreparedParameterCast,
};
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellTarget};
use oteryn_protocol_oteryn::actor_spell_v2::{
    HouseEditorList, ParameterSpellCastIntent, ParameterSpellCastResult, PrivateSpellEffect,
    PrivateSpellFeedback, SpellHouseEditor, encode_parameter_spell_cast_intent,
    encode_parameter_spell_cast_result,
};
use oteryn_simulation_determinism::SemanticTimeMicros;
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Transaction};

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static FIND_FIEND_RETRY_BARRIER:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

#[allow(
    clippy::large_enum_variant,
    reason = "transient owner result; boxing would add an allocation to the owner turn"
)]
pub enum NamedPlayerResolution {
    Found(QualifiedNamedPlayer),
    Absent(&'static str),
}

/// Private construction requires the durable name and current source access
/// reads above. The proposal remains bound to that physical SQL transaction.
pub struct QualifiedNamedPlayer {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub position: crate::foundation::MovementPositionSnapshot,
    pub transaction: String,
    pub command: CommandRef,
    pub content: [u8; 32],
}

impl QualifiedNamedPlayer {
    pub fn actor(&self) -> ExactActorRef {
        self.actor
    }
    pub fn validate(
        &self,
        runtime: &ChannelRuntimeV1,
        authority: &items::SpellItemAuthority,
    ) -> Result<(), items::SpellItemError> {
        if !authority.owns_transaction(&self.transaction)
            || self.command != authority.command()
            || self.content != authority.compatible_content_digest()
            || self.content != runtime.content_pin().server_artifact_digest()
            || runtime
                .positioned_player_for_session(self.session)
                .map_err(|_| items::SpellItemError::Rejected("named actor owner"))?
                != Some((self.actor, self.position))
            || self.position.context() != runtime.pinned_movement_context()
        {
            return Err(items::SpellItemError::Rejected(
                "named actor transaction changed",
            ));
        }
        Ok(())
    }
}

/// What the caster's transaction reads about the named player, before the owner holds a Channel
/// guard. [`qualify_named_player`] joins it with the physical owner.
pub enum NamedPlayerRead {
    Online {
        session: GameSessionId,
        transaction: String,
    },
    Absent(&'static str),
}

impl NamedPlayerRead {
    /// Where the player stands now.
    pub fn position(
        &self,
        runtime: &ChannelRuntimeV1,
    ) -> Option<crate::foundation::MovementLocalPosition> {
        let Self::Online { session, .. } = self else {
            return None;
        };
        let (_, position) = runtime.positioned_player_for_session(*session).ok()??;
        Some(position.position())
    }
}

/// A source name is a query only. Current admission and access independently qualify the
/// session inside the same caster transaction.
pub async fn read_named_player_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    root: &crate::durability::DurabilityRoot,
    authority: &items::SpellItemAuthority,
    intent: &ParameterSpellCastIntent,
) -> Result<NamedPlayerRead, SpellCastDisposition> {
    let admissions =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(root.clone());
    let targets = root
        .lookup_spell_player_names_in_transaction(
            tx,
            authority,
            intent.parameter.as_deref().unwrap_or(""),
        )
        .await
        .map_err(|_| SpellCastDisposition::NotAvailable)?;
    if targets.len() > 1 {
        return Ok(NamedPlayerRead::Absent("name_is_ambiguous"));
    }
    let Some(target) = targets.first() else {
        return Ok(NamedPlayerRead::Absent(
            "player_with_this_name_is_not_online",
        ));
    };
    let Some(session) = target.session_candidate() else {
        return Ok(NamedPlayerRead::Absent(
            "player_with_this_name_is_not_online",
        ));
    };
    let current = admissions
        .current_session_in_transaction(tx, session)
        .await
        .map_err(|_| SpellCastDisposition::NotAvailable)?;
    if current.session_state() != crate::foundation::GameSessionState::Active
        || current.current_transport().is_none()
        || current.current_control_loss_epoch().is_some()
        || current.current_character_lease().character_id().as_bytes()
            != target.character_id().as_bytes()
    {
        return Ok(NamedPlayerRead::Absent(
            "player_with_this_name_is_not_online",
        ));
    }
    if current.current_runtime_scope() != authority.runtime_scope()
        || current.current_scope_generation().get() != authority.scope_generation()
    {
        return Err(SpellCastDisposition::NotAvailable);
    }
    let target_group = crate::durability::spell_familiar_group::read_current_group_in_transaction(
        tx,
        authority,
        &admissions,
        session,
    )
    .await
    .map_err(|_| SpellCastDisposition::NotAvailable)?;
    let caster_group = crate::durability::spell_familiar_group::read_current_group_in_transaction(
        tx,
        authority,
        &admissions,
        authority.game_session_id(),
    )
    .await
    .map_err(|_| SpellCastDisposition::NotAvailable)?;
    if target_group.access() && !caster_group.access() {
        return Ok(NamedPlayerRead::Absent("source_no_error"));
    }
    let transaction: String = sqlx::query_scalar("SELECT pg_current_xact_id()::text")
        .fetch_one(&mut **tx)
        .await
        .map_err(|_| SpellCastDisposition::NotAvailable)?;
    Ok(NamedPlayerRead::Online {
        session,
        transaction,
    })
}

/// The physical owner qualifies the actor of the session the read names, under the Channel
/// guards. Only a read of the caster's own transaction reaches it.
pub fn qualify_named_player(
    read: &NamedPlayerRead,
    authority: &items::SpellItemAuthority,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
) -> Result<NamedPlayerResolution, SpellCastDisposition> {
    let (session, transaction) = match read {
        NamedPlayerRead::Online {
            session,
            transaction,
        } => (*session, transaction.clone()),
        NamedPlayerRead::Absent(reason) => return Ok(NamedPlayerResolution::Absent(reason)),
    };
    if authority.runtime_scope() != runtime.binding().runtime_scope()
        || authority.compatible_content_digest() != runtime.content_pin().server_artifact_digest()
    {
        return Err(SpellCastDisposition::NotAvailable);
    }
    let Some((actor, position)) = runtime
        .positioned_player_for_session(session)
        .map_err(|_| SpellCastDisposition::NotAvailable)?
    else {
        return Err(SpellCastDisposition::NotAvailable);
    };
    if position.context() != runtime.pinned_movement_context() {
        return Err(SpellCastDisposition::NotAvailable);
    }
    let state = states
        .get(runtime, actor, session)
        .ok_or(SpellCastDisposition::NotAvailable)?;
    if state.vitals().health == 0 {
        return Ok(NamedPlayerResolution::Absent("source_no_error"));
    }
    Ok(NamedPlayerResolution::Found(QualifiedNamedPlayer {
        actor,
        session,
        position,
        transaction,
        command: authority.command(),
        content: authority.compatible_content_digest(),
    }))
}

pub struct ParameterCastDispatch {
    pub cast: NativeCastDispatch,
    pub result: Option<ParameterSpellCastResult>,
}

impl ParameterCastDispatch {
    pub fn bare(cast: NativeCastDispatch) -> Self {
        Self { cast, result: None }
    }
}

/// The verdict refusal of a new grant; the guarded writer returns it only without a receipt.
pub const PARAMETER_NEW_GRANT_REFUSED: &str = "current new grant access";

pub fn nonce(
    tag: &[u8],
    actor: ExactActorRef,
    session: GameSessionId,
    command: u64,
    extra: &[u8],
) -> [u8; 16] {
    let h = Sha256::new()
        .chain_update(tag)
        .chain_update(actor.placement_identity())
        .chain_update(session.as_bytes())
        .chain_update(command.to_be_bytes())
        .chain_update(extra)
        .finalize();
    let mut b = [0; 16];
    b.copy_from_slice(&h[..16]);
    b[6] = (b[6] & 15) | 0x70;
    b[8] = (b[8] & 63) | 0x80;
    b
}

pub fn current_facts_match(
    p: &PreparedParameterCast,
    current: &OwnedCastFacts,
    reconnect: Option<
        &crate::durability::admission_journal::spell_reconnect::SpellReconnectTransition,
    >,
) -> bool {
    let mut binding = p.owned.binding().clone();
    let mut equipment = p.owned.equipment().clone();
    if current.binding().connection_generation != binding.connection_generation {
        let Ok(connection) =
            crate::foundation::ConnectionGeneration::new(current.binding().connection_generation)
        else {
            return false;
        };
        if !reconnect.is_some_and(|proof| {
            proof.matches(
                p.fence.connection_generation,
                connection,
                p.batch.command,
                p.fence.character_id,
                p.fence.character_lease_generation,
                p.fence.runtime_scope,
                p.fence.scope_ownership_generation.get(),
            )
        }) {
            return false;
        }
        binding.connection_generation = current.binding().connection_generation;
    }
    let expected_build = if current.binding().character_revision == binding.character_revision {
        p.owned.durable_build()
    } else if binding.character_revision.checked_add(1)
        == Some(current.binding().character_revision)
    {
        let Some(request) = p.installation.as_ref().and_then(|i| i.training.request()) else {
            return false;
        };
        binding.character_revision = current.binding().character_revision;
        equipment.character_revision = binding.character_revision;
        &request.after
    } else {
        return false;
    };
    current.binding() == &binding
        && current.equipment() == &equipment
        && current.durable_build() == expected_build
}

pub fn source_feedback(
    reason: &str,
    effect: Option<&str>,
) -> Result<Option<PrivateSpellFeedback>, SpellCastDisposition> {
    let (text, poff) = oteryn_gameplay_spell_rules::parameter_cast::source_feedback(reason, effect)
        .map_err(|_| SpellCastDisposition::NotAvailable)?;
    Ok(Some(PrivateSpellFeedback {
        text: text.into(),
        effect: if poff {
            PrivateSpellEffect::Poff
        } else {
            PrivateSpellEffect::None
        },
    }))
}

pub fn is_find_fiend(spell: &SpellDefinition) -> bool {
    matches!(&spell.execution, Execution::NativeProfile(profile) if {
        let behavior = &profile.spell()["execution"]["native_behavior"];
        behavior["key"].as_str() == Some("locate_message")
            && behavior["parameters"]["source"].as_str() == Some("nearest_fiendish")
    })
}

pub fn prepare_find_fiend(
    runtime: &ChannelRuntimeV1,
    caster: MovementLocalPosition,
    now: SemanticTimeMicros,
    parameter: Option<&str>,
    completed_threshold: Option<u32>,
) -> Result<ParameterSpellCastResult, SpellCastDisposition> {
    if parameter.is_some() {
        return Err(SpellCastDisposition::Rejected);
    }
    let Some(target) = runtime.nearest_fiendish(caster, now.get()) else {
        return Ok(ParameterSpellCastResult {
            disposition: SpellCastDisposition::Rejected,
            feedback: Some(PrivateSpellFeedback {
                text: "At the moment there is no fiend with special loot roaming this world."
                    .into(),
                effect: PrivateSpellEffect::Poff,
            }),
            editor: None,
        });
    };
    let dx = caster
        .x
        .checked_sub(target.position.x)
        .ok_or(SpellCastDisposition::Rejected)?;
    let dy = caster
        .y
        .checked_sub(target.position.y)
        .ok_or(SpellCastDisposition::Rejected)?;
    let tibia_floor =
        |floor| crate::movement::interest::tibia_floor(floor).ok_or(SpellCastDisposition::Rejected);
    let dz = i32::from(tibia_floor(caster.floor)?) - i32::from(tibia_floor(target.position.floor)?);
    let located = oteryn_gameplay_spell_rules::locate::locate_fiend(dx, dy, dz);
    let mut text = crate::spell::native_house_movement::fiend_location_message(
        &located.phrase(),
        completed_threshold,
    );
    if let Some(remaining) = target.warning(now.get()) {
        let seconds = remaining.as_secs().max(1);
        let minute = std::time::Duration::from_mins(1).as_secs();
        text.push_str(" This monster will stay fiendish for less than");
        if seconds >= minute {
            text.push_str(&format!(" {} minutes and", seconds / minute));
        }
        text.push_str(&format!(" {} seconds.", seconds % minute));
    }
    Ok(ParameterSpellCastResult {
        disposition: SpellCastDisposition::Cast,
        feedback: Some(PrivateSpellFeedback {
            text,
            effect: PrivateSpellEffect::MagicBlue,
        }),
        editor: None,
    })
}

pub fn fiend_bestiary_requirement<'a>(
    runtime: &ChannelRuntimeV1,
    content: &'a NativeGameplayState,
    caster: MovementLocalPosition,
    now: SemanticTimeMicros,
) -> Option<(&'a str, u32)> {
    let target = runtime.nearest_fiendish(caster, now.get())?;
    let policy = runtime.companion_snapshot(target.actor).ok()?.state.policy;
    let record = content.creature_profiles().records.iter().find(|record| {
        record.profile.target.key == policy.definition_key
            && record.profile.target.revision == policy.definition_revision
    })?;
    let crate::content::ProjectV2AuthoringProfileData::Creature(profile) = &record.profile.data
    else {
        return None;
    };
    Some((
        &record.profile.target.key,
        *profile.bestiary.as_ref()?.kill_thresholds.last()?,
    ))
}

pub async fn completed_fiend_bestiary(
    tx: &mut Transaction<'_, Postgres>,
    character: crate::domain::CharacterId,
    race: &str,
    threshold: u32,
) -> Result<Option<u32>, DurabilityError> {
    let count: Option<i64> = sqlx::query_scalar(
        "SELECT kill_count FROM game_character_bestiary_progress WHERE character_id=encode($1,'hex')::uuid AND race_key=$2",
    )
    .bind(character.as_bytes().as_slice())
    .bind(race)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(count
        .is_some_and(|count| count >= i64::from(threshold))
        .then_some(threshold))
}

pub fn parameter_definition(
    spell: &SpellDefinition,
) -> Option<crate::durability::item_mint::TypedDefinitionRef> {
    let identity = &spell.authored.as_ref()?.header.identity;
    Some(crate::durability::item_mint::TypedDefinitionRef {
        family: "Spell".into(),
        production_key: identity.key.clone(),
        revision_ref: identity.revision.clone(),
    })
}

#[allow(clippy::too_many_arguments)]
pub async fn prepare_parameter(
    tx: &mut Transaction<'_, Postgres>,
    authority: &items::SpellItemAuthority,
    admissions: &crate::durability::fresh_admission::FreshAdmissionStore,
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    objects: &crate::world_runtime::LocalObjectRuntime,
    content: &NativeGameplayState,
    owned: OwnedCastFacts,
    spell: &SpellDefinition,
    intent: ParameterSpellCastIntent,
    fence: CurrentCharacterGameplayFence,
    command: CommandRef,
    now: SemanticTimeMicros,
    fiend_bestiary: Option<u32>,
) -> Result<PreparedParameterCast, SpellCastDisposition> {
    let Execution::NativeProfile(profile) = &spell.execution else {
        return Err(SpellCastDisposition::Rejected);
    };
    if intent.intent.target != SpellTarget::None || intent.intent.aim_at_target || spell.aggressive
    {
        return Err(SpellCastDisposition::Rejected);
    }
    let b = owned.binding();
    let actor = b.actor;
    let session = command.game_session_id();
    if b.session != session
        || b.content_digest != content.source_digest()
        || authority.command() != command
        || authority.character_id_bytes() != b.character
    {
        return Err(SpellCastDisposition::Rejected);
    }
    let before = states
        .get(runtime, actor, session)
        .ok_or(SpellCastDisposition::Rejected)?
        .clone();
    let position = runtime
        .read_actor_position(actor)
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let p = position.position();
    let tile = crate::spell::world_execution::qualified_combat_tile(room, runtime, objects, p)
        .map_err(|_| SpellCastDisposition::NotAvailable)?;
    let operational = OperationalCastFacts {
        caster_position: crate::spell::chain::TilePosition {
            x: p.x,
            y: p.y,
            floor: p.floor,
        },
        target_position: None,
        target: None,
        line_of_sight_clear: None,
        direction_available: position.facing().is_some(),
        wheel_unlocked: None,
        in_protection_zone: tile.protection_zone(),
        target_tile_solid: None,
        target_tile_creature: None,
    };
    let caster = owned
        .caster(&before, spell, content, HarmonyMultiplier::ONE, now.get())
        .map_err(|_| SpellCastDisposition::NotAvailable)?;
    let behavior = &profile.spell()["execution"]["native_behavior"];
    let params = &behavior["parameters"];
    let mut relocation_proof = None;
    let mut cooldown_only = false;
    let mut result = ParameterSpellCastResult {
        disposition: SpellCastDisposition::Cast,
        feedback: None,
        editor: None,
    };
    let mut common = if behavior["key"].as_str() == Some("creature_appearance") {
        let group = crate::durability::spell_familiar_group::read_current_group_in_transaction(
            tx, authority, admissions, session,
        )
        .await
        .map_err(|_| SpellCastDisposition::NotAvailable)?;
        let can_illusion_all = group
            .flag("CanIllusionAll")
            .ok_or(SpellCastDisposition::NotAvailable)?;
        // Preserve the existing order for co-registered canary and live creatures.
        let policy = content
            .policies()
            .matching_registration_name(intent.parameter.as_deref().unwrap_or(""))
            .next();
        let member = policy.and_then(|policy| {
            content
                .spell_appearances()?
                .for_creature(&policy.definition_key, &policy.definition_revision)
        });
        let facts = crate::spell::native_house_movement::HouseMovementFacts::Appearance {
            outfit: member.map(|member| member.selection()),
            illusionable: policy.is_some_and(|policy| policy.flags.illusionable),
            can_illusion_all,
        };
        let mut requested_draw = false;
        let paid = crate::spell::cast::prepare_native_owner_cast_with_caster(
            &before,
            spell,
            &operational,
            crate::spell::native::Facts::House(&facts),
            now,
            &mut |_, _| {
                requested_draw = true;
                0
            },
            &caster,
        )?;
        if requested_draw {
            return Err(SpellCastDisposition::Rejected);
        }
        let mut next = paid.next;
        let refusal = match policy {
            None => Some("A creature with this name does not exist."),
            Some(policy) if !policy.flags.illusionable && !can_illusion_all => {
                Some("Sorry, not possible.")
            }
            _ => None,
        };
        if let Some(text) = refusal {
            result.disposition = SpellCastDisposition::Rejected;
            result.feedback = Some(PrivateSpellFeedback {
                text: text.into(),
                effect: PrivateSpellEffect::Poff,
            });
        } else {
            let member = member.ok_or(SpellCastDisposition::NotAvailable)?;
            let crate::spell::native::Plan::House(plan) = paid.plan else {
                return Err(SpellCastDisposition::Rejected);
            };
            let HouseMovementPlan::Appearance {
                outfit,
                duration_ms,
                ..
            } = *plan
            else {
                return Err(SpellCastDisposition::Rejected);
            };
            crate::spell::actor_conditions::apply_appearance(
                &mut next,
                outfit,
                member.look_type(),
                u32::try_from(duration_ms).map_err(|_| SpellCastDisposition::Rejected)?,
                now.get() / 1000,
            )?;
        }
        crate::spell::cast::PaidNativeCallbackCast {
            next,
            anchor: paid.anchor,
        }
    } else {
        prepare_native_callback_owner_cast_with_caster(&before, spell, &operational, now, &caster)?
    };
    match behavior["key"].as_str() {
        Some("creature_appearance") => (),
        Some("locate_message") if params["source"].as_str() == Some("nearest_fiendish") => {
            result =
                prepare_find_fiend(runtime, p, now, intent.parameter.as_deref(), fiend_bestiary)?;
        }
        Some("locate_message") if params["source"].as_str() == Some("online_player") => {
            let plan = crate::spell::find_person_execution::plan_find_person_in_transaction(
                tx,
                authority,
                admissions,
                runtime,
                profile,
                actor,
                position,
                intent.parameter.as_deref().unwrap_or(""),
            )
            .await
            .map_err(|_| SpellCastDisposition::NotAvailable)?;
            match plan {
                HouseMovementPlan::Message {
                    text,
                    effect: "magic_blue",
                } => {
                    result.feedback = Some(PrivateSpellFeedback {
                        text,
                        effect: PrivateSpellEffect::MagicBlue,
                    })
                }
                HouseMovementPlan::Refused {
                    reason,
                    effect,
                    cast_succeeds,
                    start_cooldown,
                } => {
                    result.disposition = if cast_succeeds {
                        SpellCastDisposition::Cast
                    } else {
                        SpellCastDisposition::Rejected
                    };
                    result.feedback = source_feedback(reason, effect)?;
                    if start_cooldown && !cast_succeeds {
                        common =
                            crate::spell::cast::prepare_locate_name_failure_owner_cast_with_caster(
                                &before,
                                spell,
                                &operational,
                                now,
                                &caster,
                            )?;
                        cooldown_only = true;
                    }
                }
                _ => return Err(SpellCastDisposition::Rejected),
            }
        }
        Some("house_access") if params["action"].as_str() == Some("edit_list") => {
            if intent.parameter.is_some() {
                return Err(SpellCastDisposition::Rejected);
            }
            match crate::spell::house_execution::open_aleta_editor_in_transaction(
                tx, authority, room, runtime, profile, actor, position,
            )
            .await
            {
                Ok(e) => {
                    result.editor = Some(SpellHouseEditor {
                        editor_id: e.editor_id,
                        house_key: e.house_key,
                        list: match e.list {
                            HouseList::Guest => HouseEditorList::Guest,
                            HouseList::Subowner => HouseEditorList::Subowner,
                            HouseList::Door(n) => HouseEditorList::Door(
                                std::num::NonZeroU32::new(n)
                                    .ok_or(SpellCastDisposition::Rejected)?,
                            ),
                        },
                        ownership_revision: std::num::NonZeroU64::new(e.ownership_revision)
                            .ok_or(SpellCastDisposition::Rejected)?,
                        acl_revision: e.acl_revision,
                        text: e.text,
                    })
                }
                Err(crate::spell::house_execution::Error::NotInHouse) => {
                    result.disposition = SpellCastDisposition::Rejected;
                    if params["no_house_failure_silent"].as_bool() != Some(true) {
                        result.feedback = source_feedback("not_possible", Some("poff"))?;
                    }
                }
                Err(crate::spell::house_execution::Error::Storage(
                    items::SpellItemError::Rejected("House ACL edit denied"),
                )) => {
                    result.disposition = if params["denied_cast_succeeds"].as_bool() == Some(true) {
                        SpellCastDisposition::Cast
                    } else {
                        SpellCastDisposition::Rejected
                    };
                    if result.disposition != SpellCastDisposition::Cast {
                        result.feedback = source_feedback("not_possible", Some("poff"))?;
                    }
                }
                Err(_) => return Err(SpellCastDisposition::NotAvailable),
            }
        }
        Some("vertical_move") => {
            if params["mode"].as_str() == Some("rope_up") && intent.parameter.is_some() {
                return Err(SpellCastDisposition::Rejected);
            }
            let outcome = crate::spell::world_execution::prepare_relocation(
                profile,
                intent.parameter.as_deref().unwrap_or(""),
                runtime,
                room,
                objects,
                actor,
                position,
                tx,
                authority,
            )
            .await
            .map_err(|_| SpellCastDisposition::NotAvailable)?;
            match outcome {
                crate::spell::world_execution::WorldRelocationOutcome::Move(proof) => {
                    relocation_proof = Some(proof);
                    result.feedback = Some(PrivateSpellFeedback {
                        text: String::new(),
                        effect: PrivateSpellEffect::Teleport,
                    });
                }
                crate::spell::world_execution::WorldRelocationOutcome::RopeTeleportDenied => {
                    result.feedback = Some(PrivateSpellFeedback {
                        text: String::new(),
                        effect: PrivateSpellEffect::Poff,
                    });
                }
                crate::spell::world_execution::WorldRelocationOutcome::Refused { reason } => {
                    result.disposition = SpellCastDisposition::Rejected;
                    result.feedback = source_feedback(reason, Some("poff"))?;
                }
                _ => return Err(SpellCastDisposition::Rejected),
            }
        }
        Some("house_access") if params["action"].as_str() == Some("kick") => {
            let outcome = crate::spell::world_execution::prepare_house_kick(
                profile,
                intent.parameter.as_deref().unwrap_or(""),
                runtime,
                room,
                objects,
                admissions,
                actor,
                position,
                tx,
                authority,
            )
            .await
            .map_err(|_| SpellCastDisposition::NotAvailable)?;
            match outcome {
                crate::spell::world_execution::WorldRelocationOutcome::Move(proof) => {
                    relocation_proof = Some(proof)
                }
                crate::spell::world_execution::WorldRelocationOutcome::HouseTeleportDenied => (),
                crate::spell::world_execution::WorldRelocationOutcome::Refused { reason } => {
                    result.disposition = SpellCastDisposition::Rejected;
                    result.feedback = source_feedback(reason, Some("poff"))?;
                }
                _ => return Err(SpellCastDisposition::Rejected),
            }
        }
        Some("house_access") => return Err(SpellCastDisposition::NotAvailable),
        _ => return Err(SpellCastDisposition::Rejected),
    }
    let result_bytes =
        encode_parameter_spell_cast_result(&result).map_err(|_| SpellCastDisposition::Rejected)?;
    let intent_bytes =
        encode_parameter_spell_cast_intent(&intent).map_err(|_| SpellCastDisposition::Rejected)?;
    let definition = parameter_definition(spell).ok_or(SpellCastDisposition::Rejected)?;
    let paid_success = result.disposition == SpellCastDisposition::Cast || cooldown_only;
    let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let revision = RevisionSet::new(
        "ruleset:spell-native-r20",
        &format!("content:{}", hex(&content.source_digest())),
        "world:spell-pve-candidate-r21",
        "formula:spell-p2-r20",
        "simulation:v1",
    )
    .map_err(|_| SpellCastDisposition::Rejected)?;
    let occurrence = AbilityOccurrence::new(
        &format!(
            "parameter:{}",
            hex(&nonce(
                b"oteryn:parameter-occurrence:v2",
                actor,
                session,
                command.command_id().get(),
                &intent_bytes
            ))
        ),
        revision,
    )
    .map_err(|_| SpellCastDisposition::Rejected)?;
    let mut batch=OwnerCombatBatch{caster:actor,attacker:crate::foundation::CharacterId::decode(&b.character).map_err(|_|SpellCastDisposition::Rejected)?,current_lease_generation:b.lease_generation,
        command,occurrence:occurrence.into(),anchor:paid_success.then(||common.anchor.clone()),now_us:Some(now),now_ms:now.get()/1000,effects:Vec::new(),deferred:None,
        binding:serde_json::to_vec(&json!({"intent":intent_bytes,"result":result_bytes,"spell":profile.spell(),"before":format!("{before:?}"),"paid":format!("{:?}",common.next),"owned":format!("{owned:?}")})).map_err(|_|SpellCastDisposition::Rejected)?};
    // Consume the transaction-borrowing source proof while Item locks are held.
    // The Foundation seal and real reserved destination survive unknown COMMIT.
    let relocated_actor = relocation_proof.as_ref().and_then(|proof| {
        let (actor, expected, destination) = crate::foundation::SpellRelocationProof::parts(proof);
        (expected.position() != destination).then_some(actor)
    });
    let relocation = relocation_proof
        .map(|proof| crate::foundation::QualifiedSpellRelocation::bind(&mut batch, proof))
        .transpose()
        .map_err(|_| SpellCastDisposition::Rejected)?;
    let installation = if paid_success {
        let formula = content
            .training_formula()
            .ok_or(SpellCastDisposition::NotAvailable)?;
        let training = before
            .prepare_paid_training(
                &common.next,
                &common.anchor,
                formula,
                BuildOccurrence::from_bytes(nonce(
                    b"oteryn:parameter-training:v2",
                    actor,
                    session,
                    command.command_id().get(),
                    &intent_bytes,
                ))
                .map_err(|_| SpellCastDisposition::Rejected)?,
                now.get(),
            )
            .map_err(|_| SpellCastDisposition::Rejected)?;
        let request = SpellItemTransactionRequest {
            swing_ordinal: None,
            command,
            spell: definition.clone(),
            catalog_digest: content.source_digest(),
            transaction_id: nonce(
                b"oteryn:parameter-cost:v2",
                actor,
                session,
                command.command_id().get(),
                &intent_bytes,
            ),
            event_id: nonce(
                b"oteryn:parameter-event:v2",
                actor,
                session,
                command.command_id().get(),
                &batch.binding,
            ),
            cost: crate::spell::companion_lifecycle::familiar_cost_binding(
                &before,
                &common.next,
                &common.anchor,
            )
            .map_err(|_| SpellCastDisposition::Rejected)?,
            caster_origin: Some(SourceCasterOrigin {
                actor,
                character_lease_generation: b.lease_generation,
            }),
            operations: Vec::new(),
            companion: None,
            direct_companion: None,
        };
        let physical = match &relocation {
            Some(seal) => runtime.stage_spell_batch_with_relocation(&batch, seal),
            None => runtime.stage_spell_batch(&batch),
        }
        .map_err(|_| SpellCastDisposition::Rejected)?;
        let mut player = stage_player_batch(runtime, states, &batch, Some(common.next.clone()))
            .map_err(|_| SpellCastDisposition::Rejected)?;
        if let Some(relocated_actor) = relocated_actor {
            player.stage_stairhop(runtime, states, relocated_actor, now)?;
        }
        Some(ParameterInstallation {
            request,
            training,
            paid: common.next,
            physical,
            player,
        })
    } else {
        None
    };
    Ok(PreparedParameterCast {
        actor,
        session,
        intent,
        fence,
        before,
        position,
        owned,
        batch,
        definition,
        result,
        result_bytes,
        installation,
        relocation,
    })
}

/// Moves a parked parameter attempt into its caster's marker for the resolution (§1.6).
pub fn restore_parked_parameter(
    states: &mut ChannelSpellStates,
    attempt: PreparedParameterCast,
) -> ParkedMarker {
    let (actor, session, intent, command) = (
        attempt.actor,
        attempt.session,
        attempt.intent.clone(),
        attempt.batch.command,
    );
    oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::PendingSpellMarker::restore(
        &mut states.pending_parameters,
        actor,
        session,
        command,
        intent,
        attempt,
    );
    ParkedMarker {
        kind: ParkedMarkerKind::Parameter,
        actor,
        session,
    }
}

pub enum ParameterCastPass<'a> {
    Foreground {
        connection: &'a mut Option<crate::foundation::ConnectionGeneration>,
        fiend_origin: Option<crate::foundation::MovementPositionSnapshot>,
        /// Set when contention refused the cast before it started, so that the caller's
        /// retry still spends its own budget first.
        contended: &'a mut bool,
    },
    Retained(&'a mut SpellLanePermit),
}

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    /// The lane comes first, so an attempt parked in `unresolved` is resolved before the marker
    /// is read.
    pub async fn reconcile_pending_parameters_for_control_loss<
        A: crate::gameplay_transport::spell_access_facts::CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        access: &A,
    ) -> Option<ParameterCastDispatch> {
        let Some(mut permit) = self.host.optional_spell_lane_permit().await else {
            return self
                .states
                .spell_states
                .lock()
                .await
                .has_pending_parameters(actor, session)
                .then(|| ParameterCastDispatch::bare(NativeCastDispatch::Pending));
        };
        let original = {
            let states = self.states.spell_states.lock().await;
            states
                .pending_parameters
                .iter()
                .find(|p| p.is_for(actor, session))
                .map(|p| (p.command.command_id().get(), p.intent.clone()))
        };
        let (command, intent) = original?;
        let result = self
            .host
            .cast_parameters_inner(
                actor,
                session,
                command,
                &intent,
                access,
                ParameterCastPass::Retained(&mut permit),
            )
            .await;
        if self
            .states
            .spell_states
            .lock()
            .await
            .has_pending_parameters(actor, session)
        {
            Some(ParameterCastDispatch::bare(NativeCastDispatch::Pending))
        } else {
            Some(result)
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn cast_parameters<
        A: crate::gameplay_transport::spell_access_facts::CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: &ParameterSpellCastIntent,
        access: &A,
    ) -> ParameterCastDispatch {
        self.cast_parameters_at(actor, session, command_id, intent, access, None)
            .await
    }

    /// Called by V2, speech and the action bar through the common dispatcher.
    /// The internal parameter intent never reinterprets the accepted v1 command.
    pub async fn cast_parameters_at<
        A: crate::gameplay_transport::spell_access_facts::CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: &ParameterSpellCastIntent,
        access: &A,
        fiend_origin: Option<crate::foundation::MovementPositionSnapshot>,
    ) -> ParameterCastDispatch {
        use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
        let find_fiend = self
            .spells
            .indexed(intent.intent.spell)
            .is_some_and(is_find_fiend);
        // The client does not send a refused cast again, so a cast that contention refused
        // before it started is repeated within one command window. Find Fiend reads more and
        // keeps the longer recovery window.
        let retry = if find_fiend {
            AdmissionRetryBudget::for_root(&session, self.root)
        } else {
            AdmissionRetryBudget::for_command(self.root)
        };
        // Keep the original caster binding across retries. The existing
        // retained attempt or receipt takes precedence over a new occurrence.
        let mut connection = None;
        #[cfg(any(test, feature = "test-support"))]
        let mut retry_barrier = FIND_FIEND_RETRY_BARRIER
            .try_with(std::sync::Arc::clone)
            .ok();
        loop {
            let mut contended = false;
            // A holder refusal that a later attempt recovered from must not park, and so
            // repeat, the finished command.
            let (dispatch, flagged) =
                oteryn_gameplay_dispatch_core::gameplay_transport::observe_parking(Box::pin(
                    self.host.cast_parameters_inner(
                        actor,
                        session,
                        command_id,
                        intent,
                        access,
                        ParameterCastPass::Foreground {
                            connection: &mut connection,
                            fiend_origin,
                            contended: &mut contended,
                        },
                    ),
                ))
                .await;
            let repeats =
                contended || (find_fiend && matches!(dispatch.cast, NativeCastDispatch::Pending));
            if !repeats {
                if let Some(busy) = flagged {
                    oteryn_gameplay_dispatch_core::gameplay_transport::flag_busy(busy);
                }
                return dispatch;
            }
            #[cfg(any(test, feature = "test-support"))]
            if let Some(barrier) = retry_barrier.take() {
                barrier.0.notify_one();
                barrier.1.notified().await;
            }
            if !retry
                .retries_unavailable(oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal::Unavailable)
                .await
            {
                if let Some(busy) = flagged {
                    oteryn_gameplay_dispatch_core::gameplay_transport::flag_busy(busy);
                }
                return dispatch;
            }
        }
    }
}
