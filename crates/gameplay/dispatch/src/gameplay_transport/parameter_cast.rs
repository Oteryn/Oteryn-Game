//! Explicit candidate parameter caster on the actual Channel/Character owners.
//! The original normalized v2 intent and private result survive unknown COMMIT.
#![allow(
    dead_code,
    reason = "spell import candidate; awaits its production owner caller"
)]
use super::native_combat_cast::{
    CastCaller, NativeCastDispatch, ParkedMarker, ParkedMarkerKind, UnresolvedSpellCommit,
    is_cast_contention, still_owns_cast,
};
use super::{
    ChannelSpellStates, PlayerBatchPreflight, SpellCastOutcome, check_committed_owner_batch,
    commit_owner_batch, install_owner_batch, stage_player_batch,
};
use crate::ability::{AbilityOccurrence, RevisionSet};
use crate::content::{QualifiedNativeEntryRoom, native_gameplay::NativeGameplayState};
use crate::durability::character_build::{BuildCommitOutcome, BuildOccurrence};
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::spell_items_abi::*;
use crate::durability::spell_owner_commit::{SpellLanePermit, SpellWriterPass};
use crate::durability::{DurabilityError, spell_item_transaction as items};
use crate::foundation::{
    ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId, MovementLocalPosition,
    StagedSpellBatch,
};
use crate::spell::cast::{PlayerSpellState, prepare_native_callback_owner_cast_with_caster};
use crate::spell::combat_batch::OwnerCombatBatch;
use crate::spell::harmony::HarmonyMultiplier;
use crate::spell::mana_training::PreparedPlayerTraining;
use crate::spell::native_house_movement::{HouseList, HouseMovementPlan};
use crate::spell::owned_cast_facts::OwnedCastFacts;
use crate::spell::{Execution, OperationalCastFacts, SpellDefinition};
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellTarget};
use oteryn_protocol_oteryn::actor_spell_v2::*;
use oteryn_simulation_determinism::SemanticTimeMicros;
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Transaction};
use tokio::sync::MutexGuard;

const MAX_PENDING_PARAMETERS: usize = 256;

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static FIND_FIEND_RETRY_BARRIER:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

pub use oteryn_gameplay_spell_rules::parameter_cast::{named_player_spell, native_key};
#[allow(
    clippy::large_enum_variant,
    reason = "transient owner result; boxing would add an allocation to the owner turn"
)]
pub(super) enum NamedPlayerResolution {
    Found(QualifiedNamedPlayer),
    Absent(&'static str),
}

/// Private construction requires the durable name and current source access
/// reads above. The proposal remains bound to that physical SQL transaction.
pub(in crate::gameplay_transport) struct QualifiedNamedPlayer {
    actor: ExactActorRef,
    session: GameSessionId,
    position: crate::foundation::MovementPositionSnapshot,
    transaction: String,
    command: CommandRef,
    content: [u8; 32],
}
impl QualifiedNamedPlayer {
    pub(in crate::gameplay_transport) fn actor(&self) -> ExactActorRef {
        self.actor
    }
    pub(in crate::gameplay_transport) fn validate(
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
pub(super) enum NamedPlayerRead {
    Online {
        session: GameSessionId,
        transaction: String,
    },
    Absent(&'static str),
}

impl NamedPlayerRead {
    /// Where the player stands now.
    pub(super) fn position(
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
pub(super) async fn read_named_player_in_transaction(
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
pub(super) fn qualify_named_player(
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
pub(in crate::gameplay_transport) struct ParameterCastDispatch {
    pub cast: NativeCastDispatch,
    pub result: Option<ParameterSpellCastResult>,
}
impl ParameterCastDispatch {
    fn bare(cast: NativeCastDispatch) -> Self {
        Self { cast, result: None }
    }
}
#[derive(Debug)]
pub struct PreparedParameterCast {
    actor: ExactActorRef,
    session: GameSessionId,
    intent: ParameterSpellCastIntent,
    fence: CurrentCharacterGameplayFence,
    before: PlayerSpellState,
    position: crate::foundation::MovementPositionSnapshot,
    owned: OwnedCastFacts,
    batch: OwnerCombatBatch,
    definition: crate::durability::item_mint::TypedDefinitionRef,
    result: ParameterSpellCastResult,
    result_bytes: Vec<u8>,
    /// The paid installation; `None` for a result-only cast.
    installation: Option<ParameterInstallation>,
    relocation: Option<crate::foundation::QualifiedSpellRelocation>,
}
#[derive(Debug)]
struct ParameterInstallation {
    request: SpellItemTransactionRequest,
    training: PreparedPlayerTraining,
    paid: PlayerSpellState,
    physical: StagedSpellBatch,
    player: PlayerBatchPreflight,
}
/// The verdict refusal of a new grant; the guarded writer returns it only without a receipt.
const PARAMETER_NEW_GRANT_REFUSED: &str = "current new grant access";
fn nonce(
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
fn current_facts_match(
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
pub(super) fn source_feedback(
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
pub(in crate::gameplay_transport) fn is_find_fiend(spell: &SpellDefinition) -> bool {
    matches!(&spell.execution, Execution::NativeProfile(profile) if {
        let behavior = &profile.spell()["execution"]["native_behavior"];
        behavior["key"].as_str() == Some("locate_message")
            && behavior["parameters"]["source"].as_str() == Some("nearest_fiendish")
    })
}

fn prepare_find_fiend(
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

fn fiend_bestiary_requirement<'a>(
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

async fn completed_fiend_bestiary(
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

fn parameter_definition(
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
async fn prepare_parameter(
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
impl ChannelSpellStates {
    pub fn has_pending_parameters(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        self.pending_parameters
            .iter()
            .any(|p| p.is_for(actor, session))
    }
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
    super::PendingSpellMarker::restore(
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
enum ParameterCastPass<'a> {
    Foreground {
        connection: &'a mut Option<crate::foundation::ConnectionGeneration>,
        fiend_origin: Option<crate::foundation::MovementPositionSnapshot>,
        /// Set when contention refused the cast before it started, so that the caller's
        /// retry still spends its own budget first.
        contended: &'a mut bool,
    },
    Retained(&'a mut SpellLanePermit),
}

impl super::super::ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn lock_spell_cast_owners(
        &self,
        needs_objects: bool,
    ) -> (
        MutexGuard<'_, ChannelRuntimeV1>,
        MutexGuard<'_, ChannelSpellStates>,
        Option<MutexGuard<'_, crate::world_runtime::LocalObjectRuntime>>,
    ) {
        loop {
            let runtime = self.runtime.lock().await;
            let Ok(states) = self.states.spell_states.try_lock() else {
                drop(runtime);
                drop(self.states.spell_states.lock().await);
                continue;
            };
            if !needs_objects {
                return (runtime, states, None);
            }
            if let Ok(objects) = self.door.try_lock() {
                return (runtime, states, Some(objects));
            }
            // Preserve the owner lock order while waiting outside the Channel turn.
            drop(states);
            drop(runtime);
            drop(self.door.lock().await);
        }
    }

    /// The lane comes first, so an attempt parked in `unresolved` is resolved before the marker
    /// is read.
    pub(in crate::gameplay_transport) async fn reconcile_pending_parameters_for_control_loss<
        A: super::super::spell_access_facts::CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        access: &A,
    ) -> Option<ParameterCastDispatch> {
        let Some(mut permit) = self.optional_spell_lane_permit().await else {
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
    /// The resolver of a parameter attempt parked in `unresolved` (ARCH-SPELL-LOCK-2 §1.6): the
    /// writer's retained retry path with the original attempt. An attempt the pass does not
    /// install or release goes back into `unresolved`. The caller moved the attempt into the
    /// caster's marker.
    pub(in crate::gameplay_transport) async fn resolve_parked_parameter(
        &self,
        permit: &mut SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> &'static str {
        let original = super::PendingSpellMarker::take_original(
            &mut self.states.spell_states.lock().await.pending_parameters,
            actor,
            session,
        );
        let Some((command, intent)) = original else {
            return "consumed";
        };
        let access = self.refresh_spell_access(actor, session).await;
        let dispatch = self
            .cast_parameters_inner(
                actor,
                session,
                command,
                &intent,
                &access,
                ParameterCastPass::Retained(permit),
            )
            .await;
        let leftover = {
            let mut states = self.states.spell_states.lock().await;
            super::PendingSpellMarker::take_attempt(&mut states.pending_parameters, actor, session)
        };
        if let Some(attempt) = leftover {
            permit
                .open_commit_window(attempt, UnresolvedSpellCommit::park_parameter)
                .park();
        }
        super::native_combat_cast::dispatch_outcome_token(&dispatch.cast)
    }
    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn cast_parameters<
        A: super::super::spell_access_facts::CurrentSpellAccessOwner + Sync,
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
    pub(in crate::gameplay_transport) async fn cast_parameters_at<
        A: super::super::spell_access_facts::CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: &ParameterSpellCastIntent,
        access: &A,
        fiend_origin: Option<crate::foundation::MovementPositionSnapshot>,
    ) -> ParameterCastDispatch {
        use super::super::AdmissionRetryBudget;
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
        #[cfg(test)]
        let mut retry_barrier = FIND_FIEND_RETRY_BARRIER
            .try_with(std::sync::Arc::clone)
            .ok();
        loop {
            let mut contended = false;
            // A holder refusal that a later attempt recovered from must not park, and so
            // repeat, the finished command.
            let (dispatch, flagged) =
                super::super::observe_parking(Box::pin(self.cast_parameters_inner(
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
                )))
                .await;
            let repeats =
                contended || (find_fiend && matches!(dispatch.cast, NativeCastDispatch::Pending));
            if !repeats {
                if let Some(busy) = flagged {
                    super::super::flag_busy(busy);
                }
                return dispatch;
            }
            #[cfg(test)]
            if let Some(barrier) = retry_barrier.take() {
                barrier.0.notify_one();
                barrier.1.notified().await;
            }
            if !retry
                .retries_unavailable(super::super::connection::AdmissionRefusal::Unavailable)
                .await
            {
                if let Some(busy) = flagged {
                    super::super::flag_busy(busy);
                }
                return dispatch;
            }
        }
    }
    async fn cast_parameters_inner<
        A: super::super::spell_access_facts::CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: &ParameterSpellCastIntent,
        access: &A,
        cast_pass: ParameterCastPass<'_>,
    ) -> ParameterCastDispatch {
        use super::super::spell_access_facts::{
            load_owned_cast_facts_in_transaction, qualify_owned_cast_read,
            read_owned_cast_facts_in_transaction,
        };
        use crate::durability::fresh_admission::FreshAdmissionStore;
        use crate::foundation::{CommandId, GameSessionState};
        let Some((spell, active_spell)) = self.spells.source_indexed(intent.intent.spell) else {
            return ParameterCastDispatch::bare(NativeCastDispatch::NotApplicable);
        };
        if named_player_spell(spell) || super::native_combat_cast::direct_companion_spell(spell) {
            return self
                .cast_named_player_parameters(actor, session, command_id, intent, access)
                .await;
        }
        let Execution::NativeProfile(profile) = &spell.execution else {
            return ParameterCastDispatch::bare(NativeCastDispatch::NotApplicable);
        };
        let key = profile.spell()["execution"]["native_behavior"]["key"]
            .as_str()
            .unwrap_or("");
        if !matches!(
            key,
            "creature_appearance" | "locate_message" | "house_access" | "vertical_move"
        ) {
            return ParameterCastDispatch::bare(NativeCastDispatch::NotApplicable);
        }
        let rejected = || {
            ParameterCastDispatch::bare(NativeCastDispatch::Outcome(SpellCastOutcome::rejected()))
        };
        if !active_spell || command_id == 0 {
            return rejected();
        }
        let Some(active) = self.active_generation else {
            return rejected();
        };
        let Some(content) = active.native_gameplay() else {
            return rejected();
        };
        if self.rooms().gate_parameter_cast(key).is_none() {
            return rejected();
        }
        let Ok(command) = CommandId::new(command_id).map(|id| CommandRef::new(session, id)) else {
            return rejected();
        };
        let mut retained_contention = false;
        let (caller, expected, contended, lane, fiend_origin) = match cast_pass {
            ParameterCastPass::Foreground {
                connection,
                fiend_origin,
                contended,
            } => (
                CastCaller::Foreground,
                Some(connection),
                contended,
                None,
                fiend_origin,
            ),
            ParameterCastPass::Retained(permit) => (
                CastCaller::Reconcile,
                None,
                &mut retained_contention,
                Some(permit),
                None,
            ),
        };
        let (current, _) = match FreshAdmissionStore::from_root(self.root.clone())
            .current_session_at(session)
            .await
        {
            Ok(current) => current,
            Err(error) => {
                let error = error.into();
                *contended = is_cast_contention(&error);
                return ParameterCastDispatch::bare(
                    self.settle_unreached_cast(
                        caller,
                        "parameter_session",
                        &error,
                        actor,
                        command,
                        content,
                    )
                    .await,
                );
            }
        };
        if current.session_state() != GameSessionState::Active {
            return rejected();
        }
        let connection = current.current_connection_generation();
        if let Some(expected) = expected {
            if expected.is_some_and(|generation| generation != connection) {
                return rejected();
            }
            *expected = Some(connection);
        }
        let Ok(character) =
            crate::domain::CharacterId::from_bytes(*current.commit().character_id().as_bytes())
        else {
            return rejected();
        };
        let record = match self
            .root
            .read_current_character(self.character, character)
            .await
        {
            Ok(record) => record,
            Err(error) => {
                *contended = is_cast_contention(&error);
                return ParameterCastDispatch::bare(
                    self.settle_unreached_cast(
                        caller,
                        "parameter_character",
                        &error,
                        actor,
                        command,
                        content,
                    )
                    .await,
                );
            }
        };
        let fence = CurrentCharacterGameplayFence {
            character_id: character,
            game_session_id: session,
            connection_generation: connection,
            character_lease_generation: current.current_character_lease().generation(),
            runtime_scope: current.current_runtime_scope(),
            scope_ownership_generation: current.current_scope_generation(),
            expected_character_revision: record.revision,
        };
        // Lock order (§1.2): the lane before any Channel guard.
        let mut acquired;
        let permit = match lane {
            Some(permit) => permit,
            None => {
                acquired = match self.cast_spell_lane_permit().await {
                    Ok(permit) => permit,
                    Err(error) => {
                        let error = error.into();
                        *contended = is_cast_contention(&error);
                        return ParameterCastDispatch::bare(
                            self.settle_unreached_cast(
                                caller,
                                "parameter_lane",
                                &error,
                                actor,
                                command,
                                content,
                            )
                            .await,
                        );
                    }
                };
                &mut acquired
            }
        };
        let find_fiend = is_find_fiend(spell);
        let (mut runtime, mut states) = if find_fiend {
            let (runtime, states, _) = self.lock_spell_cast_owners(false).await;
            (runtime, states)
        } else {
            (
                self.runtime.lock().await,
                self.states.spell_states.lock().await,
            )
        };
        if runtime.player_control_facts(actor, session).is_err()
            || runtime.owner_fence().is_err()
            || runtime.content_pin().server_artifact_digest() != content.source_digest()
        {
            return rejected();
        }
        // Only an actual committed physical receipt permits immediate replay.
        // The exact v2 bytes include the parameter, unlike the old v1 helper.
        let Ok(attacker) = crate::foundation::CharacterId::decode(character.as_bytes()) else {
            return rejected();
        };
        match runtime.retained_spell_batch(
            actor,
            attacker,
            fence.character_lease_generation,
            command,
        ) {
            Ok(Some(batch)) => {
                let replay = (|| {
                    let saved: serde_json::Value = serde_json::from_slice(&batch.binding).ok()?;
                    let bytes = encode_parameter_spell_cast_intent(intent).ok()?;
                    if saved["intent"] != serde_json::json!(bytes) {
                        return None;
                    }
                    let result_bytes: Vec<u8> =
                        serde_json::from_value(saved["result"].clone()).ok()?;
                    let result = decode_parameter_spell_cast_result(&result_bytes).ok()?;
                    let staged = runtime.stage_spell_batch(&batch).ok()?;
                    if staged.will_apply() {
                        return None;
                    }
                    commit_owner_batch(&mut runtime, &mut states, staged, None).ok()?;
                    Some(result)
                })();
                return match replay {
                    Some(result) => ParameterCastDispatch {
                        cast: NativeCastDispatch::Outcome(SpellCastOutcome {
                            refusal_detail: None,
                            disposition: result.disposition,
                            vitals: super::observe_vitals(&runtime, &states, actor, session),
                        }),
                        result: Some(result),
                    },
                    None => rejected(),
                };
            }
            Ok(None) => (),
            Err(_) => return rejected(),
        }
        // The marker (§1.4) stays for the whole pass; the pass holds the attempt itself.
        let retained = match states
            .pending_parameters
            .iter_mut()
            .find(|p| p.is_for(actor, session))
        {
            Some(marker) => {
                if marker.intent != *intent || marker.command != command {
                    return ParameterCastDispatch::bare(
                        caller.keep_pending("parameter_marker", "other_original"),
                    );
                }
                match marker.attempt.take() {
                    Some(attempt) => Some(attempt),
                    // The lane is held and holds nothing, so no pass or parked record owns it.
                    None => {
                        return ParameterCastDispatch::bare(
                            caller.keep_pending("parameter_marker", "original_absent"),
                        );
                    }
                }
            }
            None => {
                if states.pending_parameters.len() >= MAX_PENDING_PARAMETERS
                    || states.pending_parameters.try_reserve(1).is_err()
                {
                    return rejected();
                }
                states.pending_parameters.push(super::PendingSpellMarker {
                    actor,
                    session,
                    command,
                    intent: intent.clone(),
                    attempt: None,
                });
                None
            }
        };
        let intent = intent.clone();
        // A cancelled pass parks what it holds, so the marker is always settled (§1.6).
        let writer = SpellWriterPass::new(
            permit,
            retained,
            super::native_combat_cast::UnresolvedSpellCommit::park_parameter,
            super::native_combat_cast::UnresolvedSpellCommit::park_vacant(
                super::native_combat_cast::ParkedMarkerKind::Parameter,
                actor,
                session,
            ),
        );
        let checkout = match self.root.checkout_semantic_pass().checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(pass) => Ok(pass),
            crate::durability::CheckoutOutcome::Busy(busy) => {
                crate::gameplay_transport::flag_busy(busy);
                Err(true)
            }
            crate::durability::CheckoutOutcome::Failed(error) => {
                crate::gameplay_transport::report_checkout_failure(&error);
                Err(is_cast_contention(&error.into()))
            }
        };
        let pass = match checkout {
            Ok(pass) => pass,
            Err(busy) => {
                let (leftover, parked) = writer.finish();
                let unstarted = leftover.is_none() && !parked;
                super::PendingSpellMarker::settle(
                    &mut states.pending_parameters,
                    actor,
                    session,
                    command,
                    intent,
                    leftover,
                    parked,
                );
                if caller == CastCaller::Foreground
                    && busy
                    && unstarted
                    && still_owns_cast(&runtime, &states, actor, session, attacker, &fence)
                {
                    *contended = true;
                    return rejected();
                }
                return ParameterCastDispatch::bare(
                    caller.keep_pending("parameter_checkout", "original_unsettled"),
                );
            }
        };
        let marker_intent = intent.clone();
        // The descriptor is outside the bounded callback before any committing
        // await. Deadline cancellation cannot discard the original occurrence:
        // before the commit window it stays in the context, after it the window
        // parks it in the lane.
        // Find Fiend qualifies its current caster and target together after its durable reads.
        let guards = if find_fiend {
            drop(states);
            drop(runtime);
            None
        } else {
            Some((runtime, states))
        };
        let mut context = (self, access, writer, guards);
        let result=pass.run_with_context(&mut context,move|holder,deadline,ctx|Box::pin(async move{
            let (owner,access,writer,guards)=ctx;
            let (permit,pending)=writer.parts();
            let active=owner.active_generation.ok_or(DurabilityError::Unavailable)?;
            let content=active.native_gameplay().ok_or(DurabilityError::Unavailable)?;
            let spell=owner.spells.indexed(intent.intent.spell).ok_or(DurabilityError::Unavailable)?;
            let room=owner.rooms().gate_parameter_cast(native_key(spell)).ok_or(DurabilityError::Unavailable)?;
            let item_fence=CurrentCharacterItemFence{character_id:fence.character_id,game_session_id:session,
                connection_generation:fence.connection_generation,character_lease_generation:fence.character_lease_generation,
                runtime_scope:fence.runtime_scope,scope_ownership_generation:fence.scope_ownership_generation};
            let mut tx=items::begin_spell_owner_transaction(holder,deadline).await?;
            let authority=items::assert_spell_item_authority_in_transaction(&mut tx,permit,owner.root,owner.character,
                owner.holder,&item_fence,command,content.source_digest()).await.map_err(|_|DurabilityError::Unavailable)?;
            let fiend_io = if find_fiend {
                let read = read_owned_cast_facts_in_transaction(&mut tx,owner.root,owner.character,
                    owner.holder,&item_fence,command,active).await.map_err(|_|DurabilityError::Unavailable)?;
                let (definition, original_fence) = match pending.as_ref() {
                    Some(attempt) => (attempt.definition.clone(), attempt.fence),
                    None => (parameter_definition(spell).ok_or(DurabilityError::Unavailable)?, fence),
                };
                let history = crate::durability::spell_parameter_result::read_parameter_result_in_transaction(
                    &mut tx,&authority,&definition,&intent).await.map_err(|_|DurabilityError::Unavailable)?;
                let reconnect = crate::durability::admission_journal::spell_reconnect::prove_pending_spell_reconnect(
                    &mut tx,&authority,&original_fence,&item_fence).await?;
                let mute_end = if history.is_none() {
                    owner.root.spell_staff_mute_end_in_transaction(&mut tx, &authority).await?
                } else {
                    0
                };
                Some((read, history, reconnect, mute_end))
            } else {
                None
            };
            let mut bestiary_read = None;
            let mut fiend_turn = if let Some((_, history, _, _)) = &fiend_io {
                let fresh = history.is_none();
                Some(loop {
                    let guards = owner.lock_spell_cast_owners(fresh).await;
                    let now = owner.owner_now();
                    let requirement = if fresh && intent.parameter.is_none() {
                        let current = guards.0.read_actor_position(actor).map_err(|_| DurabilityError::Unavailable)?;
                        fiend_bestiary_requirement(&guards.0, content, current.position(), now)
                    } else {
                        None
                    };
                    let Some((race, threshold)) = requirement else {
                        break (guards, now, None);
                    };
                    if let Some((read_requirement, completed)) = bestiary_read
                        && read_requirement == (race, threshold)
                    {
                        break (guards, now, completed);
                    }
                    // Only the durable Bestiary requirement crosses the await. The
                    // next turn selects the live target again and qualifies the cast.
                    drop(guards);
                    let completed = completed_fiend_bestiary(&mut tx, fence.character_id, race, threshold).await?;
                    bestiary_read = Some(((race, threshold), completed));
                })
            } else {
                None
            };
            // S (§1.1): qualify live owner facts and reserve the staged installation.
            let verdict={
                let (runtime,states,fiend_objects,fiend_now,bestiary)=match (fiend_turn.as_mut(),guards.as_mut()){
                    (Some(((runtime,states,objects),now,bestiary)),_)=>(&mut **runtime,&mut **states,Some(objects),Some(*now),*bestiary),
                    (None,Some((runtime,states)))=>(&mut **runtime,&mut **states,None,None,None),
                    (None,None)=>return Err(DurabilityError::Unavailable),
                };
                let owned=if let Some((read,history,_,mute_end))=&fiend_io {
                    let now = fiend_now.ok_or(DurabilityError::Unavailable)?;
                    runtime.owner_fence().map_err(|_| DurabilityError::Unavailable)?;
                    if history.is_none() {
                        // The transaction has proved absence of a receipt under the current
                        // admission and Item locks. Rebuild any uncommitted proposal from
                        // the original caster position and today's live target and costs.
                        let original_position = pending.as_ref().map(|attempt| attempt.position).or(fiend_origin);
                        if let Some(installation) = pending.as_ref().and_then(|attempt| attempt.installation.as_ref())
                            && installation.physical.will_apply()
                            && runtime.actor_spell_reserved(actor)
                        {
                            runtime.release_definitely_uncommitted_spell_batch(&installation.physical)
                                .map_err(|_| DurabilityError::Unavailable)?;
                        }
                        *pending = None;
                        runtime.assert_actor_spell_unreserved(actor).map_err(|_| DurabilityError::Unavailable)?;
                        let binding = runtime.binding();
                        if binding.runtime_scope() != fence.runtime_scope
                            || binding.scope_generation() != fence.scope_ownership_generation
                            || !runtime.bound_attacker_lease(actor, session).is_ok_and(|lease| lease.character_id() == attacker && lease.accepts_generation(fence.character_lease_generation))
                            || !runtime.read_actor_position(actor).is_ok_and(|position| Some(position) == original_position)
                            || super::super::staff::staff_mute_end_is_active(*mute_end)
                            || owner.states.chat.muted_cast(session, now).is_some()
                            || super::condition_gated_cast(runtime, states, owner.spells, actor, session, &intent.intent, now).is_some()
                        {
                            return Ok(rejected());
                        }
                    }
                    let state=states.get(runtime,actor,session).ok_or(DurabilityError::Unavailable)?;
                    qualify_owned_cast_read(read,command,&item_fence,runtime,actor,state,active,
                        *access,now.get()).map_err(|_|DurabilityError::Unavailable)?
                } else {
                    let state=states.get(runtime,actor,session).ok_or(DurabilityError::Unavailable)?;
                    load_owned_cast_facts_in_transaction(&mut tx,owner.root,owner.character,owner.holder,&item_fence,
                        command,runtime,actor,state,active,*access,owner.owner_now().get()).await.map_err(|_|DurabilityError::Unavailable)?
                };
                if pending.is_none(){
                    let loaded;
                    let history=if let Some((_,history,_,_))=&fiend_io {
                        history.as_ref()
                    } else {
                        let definition=parameter_definition(spell).ok_or(DurabilityError::Unavailable)?;
                        loaded=crate::durability::spell_parameter_result::read_parameter_result_in_transaction(&mut tx,&authority,&definition,&intent).await.map_err(|_|DurabilityError::Unavailable)?;
                        loaded.as_ref()
                    };
                    if let Some(history)=history{
                        if !history.historical() || history.cost_transaction().is_some(){return Err(DurabilityError::Unavailable)}
                        let result=history.result().map_err(|_|DurabilityError::InvalidStoredState)?;
                        return Ok(ParameterCastDispatch{cast:NativeCastDispatch::Outcome(SpellCastOutcome{refusal_detail: None,disposition:result.disposition,vitals:None}),result:Some(result)})
                    }
                    let locked_objects;
                    let objects=if let Some(objects)=fiend_objects {
                        objects.as_deref().ok_or(DurabilityError::Unavailable)?
                    } else {
                        locked_objects=owner.door.lock().await;
                        &*locked_objects
                    };
                    let now = fiend_now.unwrap_or_else(|| owner.owner_now());
                    let prepared=match prepare_parameter(&mut tx,&authority,&FreshAdmissionStore::from_root(owner.root.clone()),runtime,states,room,objects,content,owned.clone(),
                        spell,intent.clone(),fence,command,now,bestiary).await{
                        Ok(p)=>p,Err(disposition)=>return Ok(ParameterCastDispatch{cast:NativeCastDispatch::Outcome(SpellCastOutcome{refusal_detail: None,disposition,vitals:None}),result:None}),
                    };
                    *pending=Some(prepared);
                }
                let attempt=pending.as_mut().ok_or(DurabilityError::Unavailable)?;
                let loaded_reconnect;
                let reconnect=match &fiend_io {
                    Some((_,_,reconnect,_))=>reconnect.as_ref(),
                    None=>{
                        loaded_reconnect=crate::durability::admission_journal::spell_reconnect::prove_pending_spell_reconnect(&mut tx,&authority,&attempt.fence,&item_fence).await?;
                        loaded_reconnect.as_ref()
                    }
                };
                if states.get(runtime,actor,session)!=Some(&attempt.before)
                    || runtime.read_actor_position(actor).map_err(|_|DurabilityError::Unavailable)?!=attempt.position
                    || !current_facts_match(attempt,&owned,reconnect)
                    || attempt.fence.character_lease_generation!=fence.character_lease_generation {
                    return Err(DurabilityError::Unavailable);
                }
                if let Some(installation)=attempt.installation.as_mut(){
                    installation.player.validate_current(runtime,states).map_err(|_|DurabilityError::Unavailable)?;
                    runtime.reserve_spell_batch(&mut installation.physical).map_err(|_|DurabilityError::Unavailable)?;
                }
                let existing=match fiend_io {
                    Some((_,history,_,_))=>history,
                    None=>crate::durability::spell_parameter_result::read_parameter_result_in_transaction(&mut tx,&authority,&attempt.definition,&attempt.intent).await.map_err(|_|DurabilityError::Unavailable)?,
                };
                if let Some(record)=&existing
                    && record.bytes()!=attempt.result_bytes.as_slice(){return Err(DurabilityError::InvalidStoredState)}
                if existing.is_none()
                    && let Some(editor)=&attempt.result.editor{
                        let presence=crate::spell::house_execution::current_house_presence(room,runtime,session,actor,attempt.position).map_err(|_|DurabilityError::Unavailable)?;
                        let list=match editor.list{HouseEditorList::Guest=>HouseList::Guest,HouseEditorList::Subowner=>HouseList::Subowner,HouseEditorList::Door(n)=>HouseList::Door(n.get())};
                        let present:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_house_editors WHERE editor_id=encode($1,'hex')::uuid)").bind(editor.editor_id.as_slice()).fetch_one(&mut *tx).await?;
                        if !present{
                        let observed=crate::durability::house_spell_acl::restage_editor_in_transaction(&mut tx,&authority,&presence,list,editor.editor_id).await.map_err(|_|DurabilityError::Unavailable)?;
                        if observed.house_key!=editor.house_key || observed.list!=list || observed.ownership_revision!=editor.ownership_revision.get() || observed.acl_revision!=editor.acl_revision || observed.text!=editor.text{return Err(DurabilityError::Unavailable)}
                        }
                    }
                owned.check_current_access(spell,fiend_now.unwrap_or_else(|| owner.owner_now()).get())
                    .map_err(|_|items::SpellItemError::Rejected(PARAMETER_NEW_GRANT_REFUSED))
            };
            // Release after S: the COMMIT and the post-commit transaction hold only the lane.
            drop(fiend_turn);
            *guards=None;
            let attempt=pending.as_ref().ok_or(DurabilityError::Unavailable)?;
            let private_result=attempt.result.clone();
            let Some(installation)=attempt.installation.as_ref() else{
                let record=crate::durability::spell_parameter_result::write_parameter_result_in_transaction(&mut tx,&authority,&attempt.definition,&attempt.intent,&attempt.result,None).await.map_err(|_|DurabilityError::Unavailable)?;
                let attempt=pending.take().ok_or(DurabilityError::Unavailable)?;
                let mut window=permit.open_commit_window(attempt,UnresolvedSpellCommit::park_parameter);
                if !record.historical(){
                    let committed=match crate::durability::spell_owner_commit::stage_parameter_result_commit(&mut tx,&record,deadline).await{
                        Ok(commit)=>crate::durability::spell_owner_commit::commit_spell_owner_transaction(tx,commit,&mut window).await,
                        Err(error)=>Err(error),
                    };
                    if let Err(error)=committed{
                        if let Ok(attempt)=window.reclaim_uncommitted(){*pending=Some(attempt);}
                        return Err(error);
                    }
                } else {drop(tx);}
                // A result-only cast installs nothing on the Channel.
                let _=window.install();
                return Ok(ParameterCastDispatch{cast:NativeCastDispatch::Outcome(SpellCastOutcome{refusal_detail: None,disposition:private_result.disposition,vitals:None}),result:Some(private_result)})
            };
            let outcome=match items::apply_spell_items_in_transaction_guarded(&mut tx,&authority,&installation.request,verdict,&crate::gameplay_transport::world_required_field_guard::player_origin(&owner.required_capabilities)).await{
                Ok(outcome)=>outcome,
                Err(items::SpellItemError::Rejected(PARAMETER_NEW_GRANT_REFUSED) | items::SpellItemError::FieldCapabilityRefused)=>{
                    // The writer holds the exact-command lock and found no historical receipt.
                    // Only a successful rollback proves this attempt cannot later COMMIT.
                    tx.rollback().await.map_err(|_|DurabilityError::Unavailable)?;
                    let (mut runtime,states,_)=owner.lock_spell_cast_owners(false).await;
                    if installation.physical.will_apply(){
                        runtime.release_definitely_uncommitted_spell_batch(&installation.physical)
                            .map_err(|_|DurabilityError::Unavailable)?;
                    }
                    *pending=None;
                    return Ok(ParameterCastDispatch{cast:NativeCastDispatch::Outcome(SpellCastOutcome{
                        refusal_detail: None,
                        disposition:SpellCastDisposition::Rejected,
                        vitals:super::observe_vitals(&runtime,&states,actor,session)}),result:None});
                }
                Err(_)=>return Err(DurabilityError::Unavailable),
            };
            let historical=matches!(outcome,SpellItemTransactionOutcome::AlreadyCommitted(_));
            let attempt=pending.take().ok_or(DurabilityError::Unavailable)?;
            let mut window=permit.open_commit_window(attempt,UnresolvedSpellCommit::park_parameter);
            // A historical outcome is marked before any fallible follow-up, so each later
            // failure parks the attempt and keeps the lane fenced.
            if historical{window.mark_already_committed();}
            let training=async{
                let attempt=window.attempt();
                let installation=attempt.installation.as_ref().ok_or(DurabilityError::Unavailable)?;
                crate::durability::spell_parameter_result::write_parameter_result_in_transaction(&mut tx,&authority,&attempt.definition,&attempt.intent,&attempt.result,Some(installation.request.transaction_id)).await.map_err(|_|DurabilityError::Unavailable)?;
                let formula=content.training_formula().ok_or(DurabilityError::Unavailable)?;
                Ok::<_,DurabilityError>(match installation.training.request(){
                    Some(request)=>Some(crate::durability::character_build::prepare_character_build_in_transaction(
                        owner.root,&mut tx,owner.character,owner.holder,CurrentCharacterGameplayFence{connection_generation:fence.connection_generation,..attempt.fence},request.clone(),formula)
                        .await.map_err(|_|DurabilityError::Unavailable)?),None=>None,
                })
            }.await;
            let training=match training{
                Ok(training)=>training,
                Err(error)=>{
                    if !historical && let Ok(attempt)=window.reclaim_uncommitted(){*pending=Some(attempt);}
                    return Err(error);
                },
            };
            let committed=match outcome{
                SpellItemTransactionOutcome::Applied(descriptor)=>{
                    match items::stage_spell_owner_commit(&mut tx,&authority,descriptor,None,None,deadline).await{
                        Ok(staged)=>crate::durability::spell_owner_commit::commit_spell_owner_transaction(tx,staged,&mut window).await,
                        Err(_)=>Err(DurabilityError::Unavailable),
                    }
                },
                SpellItemTransactionOutcome::AlreadyCommitted(descriptor)=>{
                    let proof=items::reconcile_spell_owner_commit_in_transaction(&mut tx,&authority,descriptor,None)
                        .await.map_err(|_|DurabilityError::Unavailable);drop(tx);proof
                },
            };
            let proof=match committed{
                Ok(proof)=>proof,
                Err(error)=>{
                    // Proven uncommitted: the attempt goes back to the marker. Otherwise the
                    // window parks it.
                    if let Ok(attempt)=window.reclaim_uncommitted(){*pending=Some(attempt);}
                    return Err(error);
                },
            };
            // From here every early return parks the attempt through the window's Drop.
            let training=training.map(|p|p.after_commit(&proof)).transpose().map_err(|_|DurabilityError::InvalidStoredState)?;
            let receipt=training.as_ref().map(|r|match r{BuildCommitOutcome::Committed(r)|BuildCommitOutcome::AlreadyCommitted(r)=>r});
            let (mut runtime,mut states,_)=owner.lock_spell_cast_owners(false).await;
            // Phase 1: every fallible check borrows the attempt; nothing moves.
            let checked={
                let attempt=window.attempt();
                let installation=attempt.installation.as_ref().ok_or(DurabilityError::InvalidStoredState)?;
                let anchor=attempt.batch.anchor.as_ref().ok_or(DurabilityError::InvalidStoredState)?;
                installation.training.check_install(&attempt.before,&installation.paid,anchor,receipt)
                    .map_err(|_|DurabilityError::InvalidStoredState)?;
                let preview=installation.training.qualified_preview(&installation.paid).map_err(|_|DurabilityError::InvalidStoredState)?;
                installation.player.check_rebind_training(&runtime,&states,&preview).map_err(|_|DurabilityError::InvalidStoredState)?;
                check_committed_owner_batch(&runtime,&states,&installation.physical,Some(&installation.player))
                    .map_err(|_|DurabilityError::InvalidStoredState)?
            };
            // Phase 2: no awaited work, allocation, new random draw or fallible branch.
            let attempt=window.install();
            if let Some(mut installation)=attempt.installation{
                installation.training.install_into(&mut installation.paid);
                installation.player.install_rebind_training(installation.paid);
                let _=install_owner_batch(&mut runtime,&mut states,installation.physical,Some(installation.player),checked);
                // NPC-TALK-2: a caster the spell relocated out of talk range ends its conversation.
                owner.states.chat.close_out_of_range(&runtime,session);
            }
            Ok(ParameterCastDispatch{cast:NativeCastDispatch::Outcome(SpellCastOutcome{refusal_detail: None,disposition:private_result.disposition, vitals:super::observe_vitals(&runtime,&states,actor,session)}),result:Some(private_result)})
        })).await;
        let (_, _, writer, guards) = context;
        drop(guards);
        let mut states = self.states.spell_states.lock().await;
        let (leftover, parked) = writer.finish();
        super::PendingSpellMarker::settle(
            &mut states.pending_parameters,
            actor,
            session,
            command,
            marker_intent,
            leftover,
            parked,
        );
        match result {
            Ok(result) => result,
            Err(error) => ParameterCastDispatch::bare(caller.keep_pending(
                "parameter_pass",
                crate::gameplay_transport::durability_error_token(&error),
            )),
        }
    }
}
#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    #[test]
    fn replay_binding_distinguishes_same_spell_different_player_text() {
        let a = decode_parameter_spell_cast_intent(&[
            8, 2, 18, 4, 8, 1, 16, 1, 26, 3, b'B', b'o', b'b',
        ])
        .unwrap();
        let mut b = a.clone();
        b.parameter = Some("Bobby".into());
        assert_ne!(
            encode_parameter_spell_cast_intent(&a).unwrap(),
            encode_parameter_spell_cast_intent(&b).unwrap()
        );
        let (_runtime, actor, session) =
            crate::gameplay_transport::actor_spell::tests::runtime_with_player(90);
        assert_ne!(
            nonce(
                b"parameter-test",
                actor,
                session,
                1,
                &encode_parameter_spell_cast_intent(&a).unwrap()
            ),
            nonce(
                b"parameter-test",
                actor,
                session,
                1,
                &encode_parameter_spell_cast_intent(&b).unwrap()
            )
        );
    }
    #[test]
    fn exact_source_cancel_feedback_and_unknown_reason_refusal() {
        let ambiguous = source_feedback("name_is_ambiguous", Some("poff"))
            .unwrap()
            .unwrap();
        assert_eq!(ambiguous.text, "Player name is ambiguous.");
        assert_eq!(ambiguous.effect, PrivateSpellEffect::Poff);
        let protected = source_feedback("exiva_protected", None).unwrap().unwrap();
        assert_eq!(
            protected.text,
            "The character you are trying to find with Exiva is currently protected from your spell."
        );
        assert_eq!(protected.effect, PrivateSpellEffect::None);
        assert!(source_feedback("unqualified_source_message", None).is_err());
    }
    #[test]
    fn find_fiend_uses_tibiawiki_far_threshold() {
        use crate::content::creature_policy::CompiledCreaturePolicies;
        use crate::content::native_gameplay::callback_native_policy_fixture_at;
        let (mut runtime, actor, _) =
            crate::gameplay_transport::actor_spell::tests::runtime_with_capacity(90, 16);
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../content/spells.manifest.json");
        let fixture = callback_native_policy_fixture_at(&manifest).unwrap();
        let policy = fixture
            .policies()
            .policies()
            .iter()
            .find(|policy| policy.forge_difficulty.is_some())
            .unwrap()
            .as_ref()
            .clone();
        let spawn = (
            (275, 0, 0),
            60_000,
            policy.definition_key.clone(),
            u64::try_from(policy.maximum_health).unwrap(),
            false,
        );
        runtime
            .install_companion_policies(
                CompiledCreaturePolicies::from_active_artifact(
                    runtime.content_pin().server_artifact_digest(),
                    vec![policy],
                )
                .unwrap(),
            )
            .unwrap();
        runtime
            .begin_activation_spawn_sources(vec![(vec![spawn], 5_000)])
            .unwrap();
        runtime.realize_activation_spawn_window(0).unwrap();
        let selected_at = std::time::Duration::from_mins(1).as_micros() as u64;
        runtime
            .drive_spawn_respawns(selected_at, |_, _| false)
            .unwrap();

        let origin = MovementLocalPosition {
            x: 0,
            y: 0,
            floor: 0,
        };
        runtime
            .initialize_pinned_test_position(actor, origin)
            .unwrap();
        let caster = runtime.read_actor_position(actor).unwrap().position();
        let now = SemanticTimeMicros::from_micros(selected_at);
        for (caster, expected, threshold, difficulty) in [
            (caster, "The monster is far to the east.", None, "Unknown"),
            (
                MovementLocalPosition { x: -1, ..caster },
                "The monster is very far to the east.",
                Some(500),
                "Easy",
            ),
        ] {
            let result = prepare_find_fiend(&runtime, caster, now, None, threshold).unwrap();
            assert_eq!(result.disposition, SpellCastDisposition::Cast);
            let feedback = result.feedback.unwrap();
            assert_eq!(feedback.effect, PrivateSpellEffect::MagicBlue);
            assert_eq!(
                feedback.text,
                format!(
                    "{expected} Be prepared to find a creature of difficulty level \"{difficulty}\"."
                )
            );
        }
    }

    /// MAGIC-CAST-1: on a bundle World (no fixture room, the combat room is the entry room's
    /// bundle view) locate messages and vertical moves read the combat room. House access stays
    /// closed; on a fixture World every parameter cast reads the fixture room.
    #[test]
    fn bundle_world_opens_locate_message_and_vertical_move() {
        use crate::gameplay_transport::SeamRooms;
        use crate::map::spell_tiles::tests::{id, world as bundle_world};
        let world = bundle_world();
        let world_id = crate::foundation::WorldId::decode(&id(1)).unwrap();
        let entry = crate::content::qualify_native_entry_room(world_id).unwrap();
        let start = world.start();
        let view = entry
            .bundle_view(
                world.movement_cells(entry.movement_cells()).unwrap(),
                world.frame_binding_digest(world_id),
                world.map_revision_digest(),
                crate::content::NativeEntryStart {
                    x: i32::from(start.x),
                    y: i32::from(start.y),
                    floor: -i16::from(start.floor),
                },
            )
            .unwrap();
        let bundle = SeamRooms::new(None, Some(&view));
        for key in ["locate_message", "vertical_move"] {
            assert!(std::ptr::eq(
                bundle.gate_parameter_cast(key).unwrap(),
                &view
            ));
        }
        for key in ["house_access", ""] {
            assert!(bundle.gate_parameter_cast(key).is_none(), "{key}");
        }
        let fixture = SeamRooms::new(Some(&entry), Some(&entry));
        for key in ["locate_message", "house_access", "vertical_move"] {
            let fixture = fixture.gate_parameter_cast(key).unwrap();
            assert!(std::ptr::eq(fixture, &entry), "{key}");
        }
    }
}
