//! Source and authored chests on the bundle World's real USE route. Content owns the
//! binding; DUR-03 owns the claim, reservation, replay and atomic backpack MINT.

use super::ComposedFreshAdmission;
use super::connection::{EarnedNotice, UseCommand, UseOutcome};
use super::item_ref_admission::{NativeItemWeights, generation_item_facts, pinned_index};
use super::world_map::{MapViewSource, resolve_map_target};
use crate::content::world_reward_claims::{
    BindingReport, BoundPlacement, RewardContainerItem, ServedClaim, bind_embedded_reward_claims,
    bind_reward_claims,
};
use crate::content::{
    ReferenceItemField, ReferenceItemFluid, TypedDefinitionRef as ContentItemRef,
};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::reward_claim_mint::{
    RewardClaimAchievement, RewardClaimMintContent, RewardClaimMintError, RewardClaimMintOutcome,
    RewardClaimMintRequest, RewardClaimRefusal,
};
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use crate::interaction_chest_use::{ChestUseError, chest_use_disposition, entry_chest};
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

pub(super) fn outcome(disposition: UseDisposition) -> UseOutcome {
    UseOutcome {
        disposition,
        committed: None,
        earned: EarnedNotice::NoneEarned,
        reward_granted: None,
        gate_message_id: None,
        potion_utterance: None,
        refusal_detail: None,
    }
}

pub(super) fn item_ref(item: &crate::content::TypedDefinitionRef) -> TypedDefinitionRef {
    TypedDefinitionRef {
        family: "Item".into(),
        production_key: item.key().as_str().into(),
        revision_ref: item.revision().as_str().into(),
    }
}

pub(super) fn reward_item_admitted(
    native: &crate::content::native_gameplay::NativeGameplayState,
    item: &crate::content::TypedDefinitionRef,
) -> bool {
    generation_item_facts(native, &item_ref(item)).is_ok_and(|facts| {
        facts.container_capacity.is_none_or(|capacity| capacity > 0)
            && !matches!(
                facts.stack,
                crate::durability::item_transfer::ItemStackClass::Unknown
            )
    })
}

pub(super) fn resolve_reward_chest<'a>(
    source: &MapViewSource<'_, impl crate::map::view::MapFacts>,
    target: &WorldObjectTarget,
    report: &'a BindingReport,
) -> Option<(&'a ServedClaim, &'a BoundPlacement)> {
    resolve_map_target(source, target, |key| {
        report.served.iter().find_map(|claim| {
            claim
                .placements
                .iter()
                .find(|placement| placement.bundle_placement_key == key)
                .map(|placement| (claim, placement))
        })
    })
    .ok()?
    .canonical
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Whether a reward claim is bound to this object. Content alone decides it.
    pub(super) fn bears_reward(
        &self,
        map: &crate::map::boot::BundleMap,
        target: &WorldObjectTarget,
    ) -> bool {
        #[cfg(test)]
        if self
            .states
            .quest_callbacks
            .reward_claims_fixture
            .get()
            .is_some()
        {
            return true;
        }
        let Some((generation, native)) = self
            .active_generation
            .and_then(|generation| Some((generation, generation.native_gameplay()?)))
        else {
            return false;
        };
        let source = MapViewSource {
            overlay: &map.overlay,
            facts: &map.facts,
            content_generation: generation.identity().client_artifact_digest(),
            reset_epoch: self.reset_epoch,
        };
        bind_embedded_reward_claims(map.overlay.base().as_ref(), &|item| {
            reward_item_admitted(native, item)
        })
        .is_ok_and(|report| resolve_reward_chest(&source, target, &report).is_some())
    }

    /// `None` leaves an unbound object to the existing door owner. Content binds
    /// the exact position and appearance with a source UID or authored ordinal.
    pub(super) async fn use_bundle_chest(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &crate::map::boot::BundleMap,
        target: &WorldObjectTarget,
    ) -> Option<UseOutcome> {
        if let Some(result) = self.use_viola_book(actor, command, map, target).await {
            return Some(result);
        }
        if let Some(result) = self.use_falcon_chest(actor, command, map, target).await {
            return Some(result);
        }
        if let Some(result) = self
            .use_arena_prize_chest(actor, command, map, target)
            .await
        {
            return Some(result);
        }
        #[cfg(test)]
        if let Some(shards) = self.states.quest_callbacks.reward_claims_fixture.get() {
            return self
                .use_bundle_chest_from_shards(
                    actor,
                    command,
                    map,
                    target,
                    &shards.iter().map(String::as_str).collect::<Vec<_>>(),
                )
                .await;
        }
        self.use_bundle_chest_bound(actor, command, map, target, None)
            .await
    }

    /// Server-authored claim documents enter the same binding and durable USE
    /// path as the embedded catalogue. Shards are server content, never wire input.
    #[cfg(test)]
    pub(super) async fn use_bundle_chest_from_shards(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &crate::map::boot::BundleMap,
        target: &WorldObjectTarget,
        shards: &[&str],
    ) -> Option<UseOutcome> {
        self.use_bundle_chest_bound(actor, command, map, target, Some(shards))
            .await
    }

    /// `None` binds the embedded shards with their explicit native placement
    /// aliases; supplied fixture shards keep the strict binder, as before.
    async fn use_bundle_chest_bound(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &crate::map::boot::BundleMap,
        target: &WorldObjectTarget,
        shards: Option<&[&str]>,
    ) -> Option<UseOutcome> {
        // Keep the supplied item fence current even for unbound targets: the
        // fall-through door owner checks actor control, not the full item fence.
        if let Some(expected) = command.item_fence {
            let retry = super::AdmissionRetryBudget::for_command(self.root);
            if !matches!(
                tokio::time::timeout(
                    std::time::Duration::from_secs(10),
                    retry.retry_command_guard(async || {
                        self.current_quest_fence_durable(command.game_session_id).await
                    }),
                )
                .await,
                Ok(Ok(Some(current))) if current.item_fence() == expected
            ) {
                return Some(chest_refusal(command, "Fence", UseDisposition::Rejected));
            }
        }
        let native = self.active_generation?.native_gameplay()?;
        // This is a bounded, immutable Content pass over the embedded claim catalogue.
        // Unsupported shapes and unadmitted rewards remain closed in the existing binder.
        let admitted =
            |item: &crate::content::TypedDefinitionRef| reward_item_admitted(native, item);
        let report = match shards {
            Some(shards) => bind_reward_claims(map.overlay.base().as_ref(), shards, &admitted),
            None => bind_embedded_reward_claims(map.overlay.base().as_ref(), &admitted),
        }
        .ok()?;
        let source = MapViewSource {
            overlay: &map.overlay,
            facts: &map.facts,
            content_generation: self.active_generation?.identity().client_artifact_digest(),
            reset_epoch: self.reset_epoch,
        };
        let (claim, bound) = resolve_reward_chest(&source, target, &report)?;
        if claim.requires_premium
            && !self
                .session_premium_gate(command.game_session_id)
                .await
                .premium_current()
        {
            return Some(chest_refusal(command, "Premium", UseDisposition::Rejected));
        }
        // The tower's authored final USE owns this same once claim and its progress.
        if claim.key.as_str()
            == oteryn_gameplay_quests::quest::world_callbacks::SERPENTINE_PEARL_CLAIM
        {
            return Some(chest_refusal(
                command,
                "AwardRoute",
                UseDisposition::Rejected,
            ));
        }
        if !super::native_claim_reward::admits_forgemaster_claim(
            map,
            claim,
            bound,
            self.quest_catalogue.as_deref(),
        ) {
            return Some(chest_refusal(
                command,
                "UnqualifiedClaim",
                UseDisposition::NotPossible,
            ));
        }
        let mut quest_transition = bound.placement.quest_transition.clone();
        match oteryn_gameplay_quests::quest::completion_sets::mint_transition_for_claim(
            claim.key.as_str(),
        ) {
            Ok(Some(key)) => {
                if bound.reward_callback.is_some()
                    || quest_transition
                        .as_ref()
                        .is_some_and(|current| current != key)
                {
                    return Some(chest_refusal(
                        command,
                        "QuestBinding",
                        UseDisposition::Rejected,
                    ));
                }
                quest_transition = Some(key.to_owned());
            }
            Ok(None) => {}
            Err(_) => {
                return Some(chest_refusal(
                    command,
                    "QuestBinding",
                    UseDisposition::Rejected,
                ));
            }
        }

        // Source shards bypass the entry-room Content check at boot. Resolve their
        // authored transition against this owner's loaded catalogue before any mint
        // reservation, just as canonical chests do at channel activation.
        if quest_transition.as_ref().is_some_and(|key| {
            self.quest_catalogue
                .as_ref()
                .and_then(|catalogue| catalogue.transition(key))
                .is_none()
        }) {
            return Some(chest_refusal(
                command,
                "QuestBinding",
                UseDisposition::Rejected,
            ));
        }
        if bound.reward_callback.is_some() {
            self.settle_native_claim_premium(claim, bound, command)
                .await;
        }
        Some(
            tokio::time::timeout(std::time::Duration::from_secs(10), async {
                let Some(permit) = self.optional_spell_lane_permit().await else {
                    return chest_refusal(
                        command,
                        "SpellLaneUnavailable",
                        UseDisposition::Rejected,
                    );
                };
                {
                    let (mut runtime, states) = loop {
                        let runtime = self.runtime.lock().await;
                        if let Ok(states) = self.states.spell_states.try_lock() {
                            break (runtime, states);
                        }
                        drop(runtime);
                        drop(self.states.spell_states.lock().await);
                    };
                    if !runtime
                        .player_control_facts(actor, command.game_session_id)
                        .is_ok_and(|facts| facts.control_loss.is_none())
                        || states.is_dead(actor)
                        || states.has_pending_spell_commit(actor, command.game_session_id)
                        || pinned_index(&runtime, self.active_generation).is_none()
                    {
                        return chest_refusal(command, "ActorState", UseDisposition::Rejected);
                    }
                    drop(states);
                    let Ok(position) = runtime.borrow_movement_position().read(actor) else {
                        return chest_refusal(
                            command,
                            "PositionUnavailable",
                            UseDisposition::Rejected,
                        );
                    };
                    if position.context() != runtime.pinned_movement_context() {
                        return chest_refusal(
                            command,
                            "PositionUnavailable",
                            UseDisposition::Rejected,
                        );
                    }
                    let position = position.position();
                    if position.x.abs_diff(i32::from(bound.cell.x)) > 1
                        || position.y.abs_diff(i32::from(bound.cell.y)) > 1
                        || i32::from(position.floor) != -i32::from(bound.cell.floor)
                    {
                        return chest_refusal(command, "TooFar", UseDisposition::TooFar);
                    }
                    if !self
                        .states
                        .world_gate
                        .lock()
                        .is_ok_and(|mut gate| gate.admit(actor, self.clock_origin.elapsed()))
                    {
                        return chest_refusal(command, "Exhausted", UseDisposition::Exhausted);
                    }
                }
                if bound.reward_callback.is_some() {
                    return self
                        .use_native_claim_reward(actor, command, map, claim, bound, &permit)
                        .await;
                }
                let (Some(fence), Ok(command_id), Some((reward, additional))) = (
                    command.item_fence,
                    CommandId::new(command.command_id),
                    bound.placement.items.split_first(),
                ) else {
                    return chest_refusal(command, "ClaimInput", UseDisposition::Rejected);
                };
                // The bag's one-time claim can settle the quest only after discovery.
                if claim.key.as_str() == POTIONS.claim
                    && !self
                        .root
                        .read_character_quest_state(self.character, fence.character_id)
                        .await
                        .is_ok_and(|copy| {
                            copy.tracks()
                                .get(POTIONS.track)
                                .is_some_and(|stage| *stage >= POTIONS.minimum)
                        })
                {
                    return chest_refusal(command, "QuestStage", UseDisposition::Rejected);
                }
                let command_ref = CommandRef::new(command.game_session_id, command_id);
                let claim_ref = TypedDefinitionRef {
                    family: "RewardClaim".into(),
                    production_key: claim.key.as_str().into(),
                    revision_ref: claim.revision.as_str().into(),
                };
                let bag = match self
                    .root
                    .reward_claim_backpack_for_use(
                        self.character,
                        self.holder,
                        fence,
                        command_ref,
                        claim_ref.clone(),
                        claim.cooldown_hours,
                    )
                    .await
                {
                    Ok(bag) => bag,
                    Err(error) => return logged_mint_refusal(command, error),
                };
                let (Ok(item), Ok(backpack)) = (
                    generation_item_facts(native, &item_ref(&reward.item)),
                    generation_item_facts(native, &bag),
                ) else {
                    return chest_refusal(command, "RewardItemFacts", UseDisposition::Rejected);
                };
                let root_fluid_subtype = match validate_direct_reward_fluids(
                    &reward.item,
                    bound.root_fluid_subtype,
                    &bound.contents,
                    |item| {
                        native
                            .item_policy(item.key().as_str(), item.revision().as_str())
                            .map(|policy| &policy.record().semantics.fluid)
                    },
                ) {
                    Ok(subtype) => subtype,
                    Err(disposition) => return chest_refusal(command, "InvalidFluid", disposition),
                };
                let contents = bound
                    .contents
                    .iter()
                    .map(|child| {
                        generation_item_facts(native, &item_ref(&child.item)).map(|item| {
                            RewardClaimMintContent {
                                item,
                                quantity: child.count,
                                key_number: child.key_number,
                                text: child.text.clone(),
                                fluid_subtype: child.fluid_subtype,
                                charges_remaining: child.charges_remaining,
                            }
                        })
                    })
                    .collect::<Result<Vec<_>, _>>();
                let Ok(contents) = contents else {
                    return chest_refusal(command, "RewardItemFacts", UseDisposition::Rejected);
                };
                let additional_items = additional
                    .iter()
                    .map(|reward| {
                        generation_item_facts(native, &item_ref(&reward.item)).map(|item| {
                            RewardClaimMintContent {
                                fluid_subtype: None,
                                item,
                                quantity: reward.count,
                                key_number: None,
                                text: None,
                                charges_remaining: None,
                            }
                        })
                    })
                    .collect::<Result<Vec<_>, _>>();
                let Ok(additional_items) = additional_items else {
                    return chest_refusal(command, "RewardItemFacts", UseDisposition::Rejected);
                };
                let request = RewardClaimMintRequest {
                    cooldown_hours: claim.cooldown_hours,
                    backpack_outputs: false,
                    additional_items,
                    command: command_ref,
                    claim: claim_ref,
                    source_placement: bound.placement.placement.as_str().into(),
                    item,
                    quantity: reward.count,
                    contents,
                    root_text: bound.root_text.clone(),
                    root_fluid_subtype,
                    root_charges_remaining: bound.root_charges_remaining,
                    backpack,
                    content_revision: format!(
                        "sha256:{}",
                        native
                            .source_digest()
                            .iter()
                            .map(|byte| format!("{byte:02x}"))
                            .collect::<String>()
                    ),
                    ruleset_revision: entry_chest::RULESET_REVISION.into(),
                    sim_revision: entry_chest::SIM_REVISION.into(),
                    achievement: bound.placement.achievement.as_ref().map(|key| {
                        RewardClaimAchievement {
                            key: key.clone(),
                            catalogue: self.achievements.lookup(key),
                        }
                    }),
                    quest_transition: quest_transition.clone(),
                    key_number: bound.placement.key_number,
                };
                let collect_probe = super::quest_collections::collect_probe(self, &command);
                let needs_quest_refresh = quest_transition.is_some() || collect_probe.is_some();
                self.mark_use_receipt(
                    command,
                    Some(super::session_ingress::UseReceipt::RewardMint),
                );
                let result = crate::durability::quest_state::collect_outcome::with_collect_probe(
                    collect_probe,
                    async {
                        // Refuse under the lane before freeze can commit a reservation.
                        if claim.requires_premium
                            && !self
                                .session_premium_gate(command.game_session_id)
                                .await
                                .premium_current()
                        {
                            return Err(RewardClaimMintError::AuthorityRejected);
                        }
                        let mut candidate = self
                            .root
                            .freeze_reward_claim_mint_weighted(
                                self.character,
                                self.holder,
                                fence,
                                request,
                                &NativeItemWeights(native)
                                    .with_suspended_imbuements(self, self.premium_coordinator),
                            )
                            .await?;
                        // A freeze refusal leaves the claim untouched. Arm recovery only
                        // once the mint can commit and its acknowledgement could be lost.
                        if needs_quest_refresh {
                            self.schedule_quest_refresh(command.game_session_id);
                        }
                        self.root
                            .commit_reward_claim_mint_weighted_noticed(
                                self.character,
                                self.holder,
                                fence,
                                &mut candidate,
                                Some(self.achievements.len()),
                                &NativeItemWeights(native)
                                    .with_suspended_imbuements(self, self.premium_coordinator),
                            )
                            .await
                    },
                )
                .await;
                drop(permit);
                // The mint owns the atomic obligation insert. The quest owner applies
                // it in its revision slot; admission/cadence resumes an unacknowledged
                // commit without minting the reward or advancing the track twice.
                if quest_transition.is_some() && result.is_ok() {
                    self.refresh_quest_session(command.game_session_id, false)
                        .await;
                }
                match result {
                    Ok((mint, notice)) => {
                        self.complete_consumable(command, UseDisposition::Committed);
                        super::quest_collections::after_reward(self, command).await;
                        UseOutcome {
                            earned: super::earned_notice(
                                self.achievements,
                                notice,
                                &mut super::operator_event,
                            ),
                            reward_granted: Some(reward_occurrence(mint)),
                            ..outcome(UseDisposition::Committed)
                        }
                    }
                    Err(error) => {
                        let unresolved = self.reward_use_unresolved(&error);
                        let outcome = logged_mint_refusal(command, error);
                        if !unresolved {
                            self.complete_consumable(command, outcome.disposition);
                        }
                        outcome
                    }
                }
            })
            .await
            .unwrap_or_else(|_| chest_refusal(command, "Timeout", UseDisposition::Rejected)),
        )
    }
}

pub(super) fn reward_occurrence(mint: RewardClaimMintOutcome) -> [u8; 16] {
    match mint {
        RewardClaimMintOutcome::Committed(receipt)
        | RewardClaimMintOutcome::AlreadyCommitted(receipt) => receipt.event_id,
    }
}

fn chest_refusal(command: UseCommand, reason: &str, disposition: UseDisposition) -> UseOutcome {
    log_chest_refusal(command, reason);
    outcome(disposition)
}

fn log_chest_refusal(command: UseCommand, reason: &str) {
    super::operator_event(&format!(
        "event=chest_command_refused command_id={} reason={reason}",
        command.command_id,
    ));
}

fn logged_mint_refusal(command: UseCommand, error: RewardClaimMintError) -> UseOutcome {
    let reason = match &error {
        RewardClaimMintError::Refused(reason) => format!("{reason:?}"),
        RewardClaimMintError::Unavailable(error) if error.is_holder_unavailable() => {
            "MintHolderBusy".into()
        }
        RewardClaimMintError::Unavailable(_) => "MintUnavailable".into(),
        _ => "MintRejected".into(),
    };
    log_chest_refusal(command, &reason);
    mint_refusal(error)
}

fn mint_refusal(error: RewardClaimMintError) -> UseOutcome {
    match error {
        RewardClaimMintError::Refused(
            RewardClaimRefusal::NoMainBackpack | RewardClaimRefusal::MainBackpackFull,
        ) => outcome(UseDisposition::NoRoom),
        RewardClaimMintError::Refused(RewardClaimRefusal::CarryingCapacity) => UseOutcome {
            refusal_detail: Some(RefusalDetail::NotEnoughCapacity),
            ..outcome(UseDisposition::Rejected)
        },
        _ => outcome(chest_use_disposition(&ChestUseError::Mint(error))),
    }
}

fn validate_direct_reward_fluids<'a>(
    root_item: &ContentItemRef,
    root_fluid_subtype: Option<u8>,
    contents: &[RewardContainerItem],
    fluid_policy: impl Fn(&ContentItemRef) -> Option<&'a ReferenceItemField<ReferenceItemFluid>>,
) -> Result<Option<u8>, UseDisposition> {
    // Match the quest reward owner's variable-vessel admission. A
    // content fluid modifier cannot turn an ordinary Item into a vessel.
    let admits = |item: &ContentItemRef, subtype: Option<u8>| {
        subtype.is_none()
            || matches!(
                fluid_policy(item),
                Some(ReferenceItemField::Known(ReferenceItemFluid {
                    fluid_type: ReferenceItemField::NotApplicable
                }))
            )
    };
    if !admits(root_item, root_fluid_subtype)
        || contents
            .iter()
            .any(|child| !admits(&child.item, child.fluid_subtype))
    {
        return Err(UseDisposition::Rejected);
    }
    Ok(root_fluid_subtype)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::{DefinitionFamily, DefinitionRevisionRef, ProductionKey};

    #[test]
    fn chest_mint_refusal_logs_typed_reason_and_preserves_capacity_detail()
    -> Result<(), &'static str> {
        let mut uuid = [0x11; 16];
        uuid[6] = 0x70;
        uuid[8] = 0x80;
        let command = UseCommand {
            game_session_id: crate::foundation::GameSessionId::decode(&uuid)
                .map_err(|_| "session")?,
            command_id: 27,
            item_fence: None,
        };
        let lines = oteryn_error_codes::capture(|| {
            let result = logged_mint_refusal(
                command,
                RewardClaimMintError::Refused(RewardClaimRefusal::CarryingCapacity),
            );
            assert_eq!(result.disposition, UseDisposition::Rejected);
            assert_eq!(
                result.refusal_detail,
                Some(RefusalDetail::NotEnoughCapacity)
            );
        });
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("event=chest_command_refused"));
        assert!(lines[0].contains("command_id=27"));
        assert!(lines[0].contains("reason=CarryingCapacity"));
        Ok(())
    }

    #[test]
    fn train6_direct_reward_root_uses_native_vessel_policy()
    -> Result<(), Box<dyn std::error::Error>> {
        let revision = DefinitionRevisionRef::new("definition-r1")?;
        let vessel = ContentItemRef::new(
            DefinitionFamily::Item,
            ProductionKey::new("oteryn:item.tibia.i2901")?,
            revision.clone(),
        );
        let ordinary_item = ContentItemRef::new(
            DefinitionFamily::Item,
            ProductionKey::new("oteryn:item.tibia.i3031")?,
            revision,
        );
        let vessel_policy = ReferenceItemField::Known(ReferenceItemFluid {
            fluid_type: ReferenceItemField::NotApplicable,
        });
        let ordinary_policy = ReferenceItemField::NotApplicable;
        let fluid_policy = |item: &ContentItemRef| {
            if item == &vessel {
                Some(&vessel_policy)
            } else if item == &ordinary_item {
                Some(&ordinary_policy)
            } else {
                None
            }
        };
        let subtype = Some(3);
        let child = RewardContainerItem {
            fluid_subtype: subtype,
            item: vessel.clone(),
            count: 1,
            key_number: None,
            text: None,
            charges_remaining: None,
        };
        assert_eq!(
            validate_direct_reward_fluids(&vessel, subtype, &[], fluid_policy),
            Ok(subtype),
        );
        assert_eq!(
            validate_direct_reward_fluids(
                &ordinary_item,
                None,
                std::slice::from_ref(&child),
                fluid_policy,
            ),
            Ok(None),
        );
        assert_eq!(
            validate_direct_reward_fluids(
                &ordinary_item,
                None,
                &[RewardContainerItem {
                    item: ordinary_item.clone(),
                    ..child
                }],
                fluid_policy,
            ),
            Err(UseDisposition::Rejected),
        );
        assert_eq!(
            validate_direct_reward_fluids(&ordinary_item, subtype, &[], fluid_policy),
            Err(UseDisposition::Rejected),
        );
        Ok(())
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PotionsContent {
    claim: &'static str,
    track: &'static str,
    minimum: i64,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static POTIONS: std::sync::LazyLock<PotionsContent> = std::sync::LazyLock::new(|| {
    let content: PotionsContent = serde_json::from_str(include_str!(
        "../../../../../content/quests/strong-potions-claim.json"
    ))
    .expect("invalid quests/strong-potions-claim content");

    content
});

#[test]
fn load_potions_content() {
    assert!(!POTIONS.claim.is_empty());
}
