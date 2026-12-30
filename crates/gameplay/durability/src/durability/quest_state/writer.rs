#[cfg(feature = "test-support")]
mod world_fixture;

mod inactive_exchange;

use super::super::db::begin_type2_transaction;
use super::super::reward_claim_mint::quest::QuestRewardAdmission;
use super::*;
use oteryn_gameplay_quests::quest::world_change_journals::{LUMBERJACK_PROGRAM, LUMBERJACK_QUEST};

#[cfg(feature = "test-support")]
#[path = "writer/ground_fixture.rs"]
mod ground_fixture;

#[cfg(test)]
mod personal_event_tests;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct WriterFacts {
    iceberg_world: &'static str,
    iceberg: &'static str,
    crossing: &'static str,
    patrol: &'static str,
    first: &'static str,
    third: &'static str,
    fire: &'static str,
    fire_entry: &'static str,
    fire_world: &'static str,
    hoard: &'static str,
    chip: &'static str,
    clearing: &'static str,
    pub(super) grizzly: &'static str,
    pub(super) inquisition: &'static str,
    pub(super) inquisition_track: &'static str,
    pub(super) palace: super::lost_palace_raider::Milestones,
    pub(super) spike: &'static str,
    chest: &'static str,
    brooch: &'static str,
    entered: &'static str,
    redeemed: &'static str,
}

// These embedded selectors are required for both admission and receipt replay.
#[allow(clippy::expect_used)]
pub(super) static WRITER: std::sync::LazyLock<WriterFacts> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/native-facts/transition-writer.json"
    ))
    .expect("invalid quest writer facts")
});

#[test]
fn quest_writer_facts_load() {
    assert_ne!(WRITER.iceberg, WRITER.fire);
    assert_ne!(WRITER.crossing, WRITER.patrol);
}

/// Empty donor missions stay unavailable. Selected personal programmes and
/// surveys require their exact canonical operation and physical cause; live
/// Premium, map/reset and native placement evidence still belongs to consume.
fn unavailable_personal_event(
    transition: &oteryn_gameplay_quests::quest::QuestTransition,
    cause: QuestCause,
    world_context: bool,
    callback: Option<&oteryn_gameplay_quests::quest::world_callbacks::Callback>,
    native_death: bool,
) -> bool {
    use oteryn_gameplay_quests::quest::{
        authored_bindings, world_callbacks, world_change_journals,
    };
    if !matches!(
        authored_bindings::personal_event_profile(&transition.quest),
        Some(authored_bindings::PersonalEventProfile::Unavailable { .. })
    ) {
        return false;
    }
    if world_context
        && callback.is_some_and(|callback| {
            matches!(
                (callback.trigger, cause),
                (world_callbacks::Trigger::Use, QuestCause::Use(_))
                    | (world_callbacks::Trigger::StepIn, QuestCause::Step(_))
            ) && world_change_journals::selected_personal_world_transition(transition, callback)
        })
    {
        return false;
    }
    if native_death
        && callback.is_none()
        && matches!(cause, QuestCause::CreatureDeath(_))
        && world_change_journals::selected_personal_counter_transition(transition)
    {
        return false;
    }
    if native_death
        && callback.is_none()
        && matches!(cause, QuestCause::CreatureDeath(_))
        && transition.world_change.as_deref() == Some(WRITER.iceberg_world)
        && transition.quest == WRITER.iceberg
    {
        return false;
    }
    let (required_world, completes) = if transition.quest == WRITER.iceberg {
        if transition.key == WRITER.crossing {
            (Some(WRITER.iceberg_world), false)
        } else if transition.key == WRITER.patrol {
            (None, true)
        } else if transition.key == WRITER.first || transition.key == WRITER.third {
            (None, false)
        } else {
            return true;
        }
    } else if transition.quest == WRITER.fire && transition.key == WRITER.fire_entry {
        (Some(WRITER.fire_world), false)
    } else {
        return true;
    };
    if !world_context || !matches!(cause, QuestCause::Step(_)) {
        return true;
    }
    let Some(callback) = callback else {
        return true;
    };
    !(callback.key == transition.key
        && callback.quest == transition.quest
        && callback.trigger == world_callbacks::Trigger::StepIn
        && callback.actor_kind == world_callbacks::ActorKind::Player
        && callback.requires_world_admission
        && callback.selector.native.is_some()
        && callback
            .admission
            .as_ref()
            .is_some_and(|gate| gate.premium && !gate.regular_blessings && !gate.promotion)
        && callback.world_change.as_deref() == required_world
        && transition.completes == completes
        && (completes || transition.experience.is_none())
        && world_callbacks::primary_transition(callback)
            .is_ok_and(|canonical| canonical == *transition))
}

impl DurabilityRoot {
    // One owed Collect settlement carries the fence, node proof, definition and gate together.
    #[allow(clippy::too_many_arguments)]
    pub async fn commit_owed_quest_collect<G: grizzly::GrizzlyPremiumGate>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        origin: CommandRef,
        transition_key: String,
        catalogue: Arc<QuestStateCatalogue>,
        gate: &G,
    ) -> Result<QuestTransitionOutcome> {
        use super::collect_outcome::OwedSettle;
        let Some(collection) = catalogue
            .authored_bindings()
            .into_iter()
            .flat_map(|bindings| &bindings.quests)
            .flat_map(|quest| &quest.stages)
            .find_map(|stage| match &stage.trigger {
                oteryn_gameplay_quests::quest::authored_bindings::Trigger::Collect { collection }
                    if collection.key == transition_key => Some(collection),
                _ => None,
            })
        else {
            // A key the catalogue no longer authors can never pay; it lapses under the fence.
            self.settle_owed_quest_collect(
                authority,
                node,
                fence,
                origin,
                &transition_key,
                None,
                OwedSettle::Lapsed("UNKNOWN_KEY"),
            )
            .await?;
            return Ok(QuestTransitionOutcome::Refused(QuestRefusal::NotSupported));
        };
        let definition_identity = collection
            .definition_identity()
            .map_err(|_| CharacterProgressionError::InvalidInput)?;
        let request = QuestTransitionRequest {
            transition_key: transition_key.clone(),
            cause: QuestCause::Command(origin),
        };
        let outcome = super::collect_outcome::with_owed_request(
            super::collect_outcome::OwedRequest {
                origin,
                transition_key: transition_key.clone(),
                definition_identity,
            },
            self.commit_quest_inner::<_, 0>(
                authority, node, fence, request, catalogue, None, None, None, None, gate, None,
                None, None, None, None, None, None, None,
            ),
        )
        .await?;
        // A committed payout marked its row paid in its own transaction. Every other outcome
        // settles through the one fenced settle transaction; an error keeps the row owed.
        let settle = match &outcome {
            QuestTransitionOutcome::Committed(_) | QuestTransitionOutcome::ObligationClosed => None,
            QuestTransitionOutcome::AlreadyCommitted(_) => Some(OwedSettle::Paid),
            QuestTransitionOutcome::Refused(refusal) => Some(OwedSettle::Lapsed(refusal.code())),
        };
        if let Some(to) = settle {
            self.settle_owed_quest_collect(
                authority,
                node,
                fence,
                origin,
                &transition_key,
                Some(definition_identity),
                to,
            )
            .await?;
        }
        Ok(outcome)
    }

    /// Sample the same transaction timestamp used by quest elapsed-time predicates.
    pub async fn read_quest_clock(&self) -> StoredResult<i64> {
        if !self.has_read_connections() {
            let root = self.clone();
            return self
                .issue_semantic_pass_in_turn()
                .await?
                .run(move |holder, deadline| {
                    Box::pin(async move {
                        let mut tx = begin_semantic_transaction(holder, deadline).await?;
                        let now = root.quest_transaction_seconds(&mut tx).await?;
                        super::super::db::commit_semantic_read(tx, deadline).await?;
                        Ok(now)
                    })
                })
                .await;
        }
        let mut root = self.clone();
        self.run_pooled_read(&mut root, |connection, deadline, root| {
            Box::pin(async move {
                let mut tx =
                    super::super::db::begin_observation_transaction(connection, deadline).await?;
                let now = root.quest_transaction_seconds(&mut tx).await?;
                super::super::db::commit_semantic_read(tx, deadline).await?;
                Ok(now)
            })
        })
        .await
    }

    async fn quest_transaction_seconds(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    ) -> StoredResult<i64> {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(clock) = self.quest_test_clock_handle() {
            let configured = clock.load(std::sync::atomic::Ordering::Acquire);
            if configured >= 0 {
                return Ok(configured);
            }
        }
        Ok(
            sqlx::query_scalar("SELECT floor(extract(epoch FROM now()))::bigint")
                .fetch_one(&mut **tx)
                .await?,
        )
    }

    /// Isolated source fixtures exercise the production reward transaction without adding quest content.
    #[cfg(feature = "test-support")]
    #[allow(
        clippy::too_many_arguments,
        reason = "fixture preserves every production authority and reward admission input"
    )]
    pub async fn commit_fixture_quest_reward(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        request: QuestTransitionRequest,
        catalogue: Arc<QuestStateCatalogue>,
        admission: QuestRewardAdmission<'_>,
        callback: oteryn_gameplay_quests::quest::reward_callbacks::RewardCallback,
    ) -> Result<QuestTransitionOutcome> {
        self.commit_fixture_quest_reward_with_premium(
            authority,
            node,
            fence,
            request,
            catalogue,
            admission,
            callback,
            &grizzly::NoGrizzlyPremium,
        )
        .await
    }

    /// The same, for an account whose Premium `premium` answers.
    #[cfg(feature = "test-support")]
    #[allow(
        clippy::too_many_arguments,
        reason = "fixture preserves every production authority and reward admission input"
    )]
    pub async fn commit_fixture_quest_reward_with_premium<G: grizzly::GrizzlyPremiumGate>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        request: QuestTransitionRequest,
        catalogue: Arc<QuestStateCatalogue>,
        admission: QuestRewardAdmission<'_>,
        callback: oteryn_gameplay_quests::quest::reward_callbacks::RewardCallback,
        premium: &G,
    ) -> Result<QuestTransitionOutcome> {
        self.commit_quest_inner_resolved::<_, 0>(
            authority,
            node,
            fence,
            request,
            catalogue,
            None,
            None,
            None,
            None,
            premium,
            None,
            None,
            Some(admission),
            None,
            None,
            None,
            None,
            None,
            std::slice::from_ref(&callback),
            &[],
        )
        .await
    }

    /// The same immutable fixture resolution as NPC rewards, retaining every World fence.
    #[cfg(feature = "test-support")]
    #[allow(
        clippy::too_many_arguments,
        reason = "fixture retains the complete production World admission tuple"
    )]
    pub async fn commit_fixture_world_reward(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        request: QuestTransitionRequest,
        catalogue: Arc<QuestStateCatalogue>,
        permit: &super::super::spell_owner_commit::SpellLanePermit,
        context: super::super::quest_world_callback::QuestWorldContext,
        admission: QuestRewardAdmission<'_>,
        callback: oteryn_gameplay_quests::quest::world_callbacks::Callback,
    ) -> Result<QuestTransitionOutcome> {
        // Rewardless admission fixtures still exercise the same world writer;
        // only an actual item reward supplies the MINT participant.
        let reward_admission = callback.has_item_reward().then_some(admission);
        self.commit_quest_inner_resolved::<_, 0>(
            authority,
            node,
            fence,
            request,
            catalogue,
            Some((permit, context.into(), Some(admission.native))),
            None,
            None,
            None,
            &grizzly::NoGrizzlyPremium,
            None,
            None,
            reward_admission,
            None,
            None,
            None,
            None,
            None,
            &[],
            std::slice::from_ref(&callback),
        )
        .await
    }

    /// The same immutable fixture resolution as NPC rewards, retaining every World fence.
    #[cfg(feature = "test-support")]
    #[allow(
        clippy::too_many_arguments,
        reason = "fixture retains the complete production World admission tuple"
    )]
    pub async fn commit_fixture_world_admission<G: grizzly::GrizzlyPremiumGate>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        request: QuestTransitionRequest,
        catalogue: Arc<QuestStateCatalogue>,
        permit: &super::super::spell_owner_commit::SpellLanePermit,
        context: super::super::quest_world_callback::QuestWorldContext,
        gate: &G,
        callback: oteryn_gameplay_quests::quest::world_callbacks::Callback,
    ) -> Result<QuestTransitionOutcome> {
        self.commit_quest_inner_resolved::<_, 0>(
            authority,
            node,
            fence,
            request,
            catalogue,
            Some((permit, context.into(), None)),
            None,
            None,
            None,
            gate,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            &[],
            std::slice::from_ref(&callback),
        )
        .await
    }

    /// Commit one quest transition (§4-§5). Exact replay of the receipt key returns the receipt
    /// under the current recovery fence without session authority; another cause kind on the
    /// same key conflicts. A new request is fenced like an XP award, refused while a death's
    /// respawn is pending, and validated against the locked values: a refusal writes nothing to
    /// the quest relations or the revision chain. `catalogue` must be the Character's current
    /// content revision; an unknown transition is `InvalidInput`.
    /// Runtime callers reach it only through a
    /// [`RevisionSlot`](super::super::character_revision_sequencer::RevisionSlot) (CHAR-REV-SEQ-1).
    pub async fn commit_character_quest_transition(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        request: QuestTransitionRequest,
        catalogue: Arc<QuestStateCatalogue>,
    ) -> Result<QuestTransitionOutcome> {
        self.commit_quest_inner::<_, 0>(
            authority,
            node,
            fence,
            request,
            catalogue,
            None,
            None,
            None,
            None,
            &grizzly::NoGrizzlyPremium,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .await
    }

    /// Content-bound World callers share the existing selected-input writer and Premium owner.
    #[allow(clippy::too_many_arguments)]
    pub async fn commit_character_world_callback_with_native_and_gate<
        G: grizzly::GrizzlyPremiumGate,
    >(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        request: QuestTransitionRequest,
        catalogue: Arc<QuestStateCatalogue>,
        permit: &super::super::spell_owner_commit::SpellLanePermit,
        context: super::super::quest_world_callback::QuestWorldContext,
        native: Option<&oteryn_gameplay_content::content::native_gameplay::NativeGameplayState>,
        gate: &G,
    ) -> Result<QuestTransitionOutcome> {
        self.commit_character_world_callback_with_items_selected(
            authority,
            node,
            fence,
            request,
            catalogue,
            permit,
            context.into(),
            native,
            None,
            gate,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn commit_character_world_callback_with_reward_and_gate<
        G: grizzly::GrizzlyPremiumGate,
    >(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        request: QuestTransitionRequest,
        catalogue: Arc<QuestStateCatalogue>,
        permit: &super::super::spell_owner_commit::SpellLanePermit,
        context: super::super::quest_world_callback::QuestWorldContext,
        admission: QuestRewardAdmission<'_>,
        premium: &G,
    ) -> Result<QuestTransitionOutcome> {
        self.commit_character_world_callback_with_items_selected(
            authority,
            node,
            fence,
            request,
            catalogue,
            permit,
            context.into(),
            Some(admission.native),
            Some(admission),
            premium,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn commit_character_world_reward<G: grizzly::GrizzlyPremiumGate>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        request: QuestTransitionRequest,
        catalogue: Arc<QuestStateCatalogue>,
        permit: &super::super::spell_owner_commit::SpellLanePermit,
        context: super::super::quest_world_callback::QuestWorldContext,
        admission: QuestRewardAdmission<'_>,
        premium: &G,
    ) -> Result<QuestTransitionOutcome> {
        self.commit_character_world_callback_with_reward_and_gate(
            authority, node, fence, request, catalogue, permit, context, admission, premium,
        )
        .await
    }

    /// Native authored actor admission uses the existing registered premium owner.
    pub async fn commit_character_quest_transition_with_admission<
        G: grizzly::GrizzlyPremiumGate,
    >(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        request: QuestTransitionRequest,
        catalogue: Arc<QuestStateCatalogue>,
        gate: &G,
    ) -> Result<QuestTransitionOutcome> {
        self.commit_quest_inner::<_, 0>(
            authority, node, fence, request, catalogue, None, None, None, None, gate, None, None,
            None, None, None, None, None, None,
        )
        .await
    }

    /// A content-bound world callback uses the same fenced quest writer and receipt.
    #[allow(clippy::too_many_arguments)]
    pub async fn commit_character_world_callback(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        request: QuestTransitionRequest,
        catalogue: Arc<QuestStateCatalogue>,
        permit: &super::super::spell_owner_commit::SpellLanePermit,
        context: super::super::quest_world_callback::QuestWorldContext,
        native: Option<&oteryn_gameplay_content::content::native_gameplay::NativeGameplayState>,
    ) -> Result<QuestTransitionOutcome> {
        self.commit_character_world_callback_with_items(
            authority, node, fence, request, catalogue, permit, context, native, None,
        )
        .await
    }

    /// Retain the World context, selected custody and explicit Premium authority in one fenced writer.
    #[allow(clippy::too_many_arguments)]
    pub async fn commit_character_world_callback_with_items(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        request: QuestTransitionRequest,
        catalogue: Arc<QuestStateCatalogue>,
        permit: &super::super::spell_owner_commit::SpellLanePermit,
        context: super::super::quest_world_callback::QuestWorldContext,
        native: Option<&oteryn_gameplay_content::content::native_gameplay::NativeGameplayState>,
        admission: Option<QuestRewardAdmission<'_>>,
    ) -> Result<QuestTransitionOutcome> {
        self.commit_character_world_callback_with_items_selected(
            authority,
            node,
            fence,
            request,
            catalogue,
            permit,
            context.into(),
            native,
            admission,
            &grizzly::NoGrizzlyPremium,
        )
        .await
    }

    /// Retain the World context, selected custody and explicit Premium authority in one fenced writer.
    #[allow(clippy::too_many_arguments)]
    pub async fn commit_character_world_callback_with_items_selected<
        G: grizzly::GrizzlyPremiumGate,
    >(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        request: QuestTransitionRequest,
        catalogue: Arc<QuestStateCatalogue>,
        permit: &super::super::spell_owner_commit::SpellLanePermit,
        context: super::super::quest_world_callback::QuestWorldToolContext,
        native: Option<&oteryn_gameplay_content::content::native_gameplay::NativeGameplayState>,
        admission: Option<QuestRewardAdmission<'_>>,
        premium: &G,
    ) -> Result<QuestTransitionOutcome> {
        self.commit_quest_inner::<G, 0>(
            authority,
            node,
            fence,
            request,
            catalogue,
            Some((permit, context, native)),
            None,
            None,
            None,
            premium,
            None,
            None,
            admission,
            None,
            None,
            None,
            None,
            None,
        )
        .await
    }

    /// Retain the World context, selected custody and explicit Premium authority in one fenced writer.
    #[allow(clippy::too_many_arguments)]
    pub async fn commit_character_world_callback_with_items_and_premium<
        G: grizzly::GrizzlyPremiumGate,
    >(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        request: QuestTransitionRequest,
        catalogue: Arc<QuestStateCatalogue>,
        permit: &super::super::spell_owner_commit::SpellLanePermit,
        context: impl Into<super::super::quest_world_callback::QuestWorldToolContext>,
        native: Option<&oteryn_gameplay_content::content::native_gameplay::NativeGameplayState>,
        admission: Option<QuestRewardAdmission<'_>>,
        premium: &G,
    ) -> Result<QuestTransitionOutcome> {
        self.commit_character_world_callback_with_items_selected(
            authority,
            node,
            fence,
            request,
            catalogue,
            permit,
            context.into(),
            native,
            admission,
            premium,
        )
        .await
    }

    /// Retain the World context, selected custody and explicit Premium authority in one fenced writer.
    #[allow(clippy::too_many_arguments)]
    pub async fn commit_character_world_callback_with_requirements<
        G: grizzly::GrizzlyPremiumGate,
    >(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        request: QuestTransitionRequest,
        catalogue: Arc<QuestStateCatalogue>,
        permit: &super::super::spell_owner_commit::SpellLanePermit,
        context: impl Into<super::super::quest_world_callback::QuestWorldToolContext>,
        native: Option<&oteryn_gameplay_content::content::native_gameplay::NativeGameplayState>,
        admission: Option<QuestRewardAdmission<'_>>,
        premium: &G,
    ) -> Result<QuestTransitionOutcome> {
        self.commit_character_world_callback_with_items_selected(
            authority,
            node,
            fence,
            request,
            catalogue,
            permit,
            context.into(),
            native,
            admission,
            premium,
        )
        .await
    }

    /// Bloodshade's fixed access purchase uses the existing fee owner and then
    /// this same Quest writer in one physical transaction.
    pub async fn commit_rotten_blood_access_purchase(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        payment: super::rotten_blood_access::RottenBloodAccessPayment,
        catalogue: Arc<QuestStateCatalogue>,
    ) -> Result<QuestTransitionOutcome> {
        let request = payment.request();
        self.commit_quest_inner::<_, 0>(
            authority,
            node,
            fence,
            request,
            catalogue,
            None,
            None,
            None,
            None,
            &grizzly::NoGrizzlyPremium,
            None,
            Some(payment),
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .await
    }

    /// NPC reward effects participate in the same fenced QuestState transaction.
    #[allow(
        clippy::too_many_arguments,
        reason = "binds the existing authority and Quest transition to admitted reward participants"
    )]
    pub(crate) async fn commit_character_quest_reward<G: grizzly::GrizzlyPremiumGate>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        request: QuestTransitionRequest,
        catalogue: Arc<QuestStateCatalogue>,
        admission: QuestRewardAdmission<'_>,
        gate: &G,
    ) -> Result<QuestTransitionOutcome> {
        self.commit_quest_inner::<_, 0>(
            authority,
            node,
            fence,
            request,
            catalogue,
            None,
            None,
            None,
            None,
            gate,
            None,
            None,
            Some(admission),
            None,
            None,
            None,
            None,
            None,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::durability) async fn commit_quest_inner<
        G: grizzly::GrizzlyPremiumGate,
        const N: usize,
    >(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        request: QuestTransitionRequest,
        catalogue: Arc<QuestStateCatalogue>,
        context: Option<(
            &super::super::spell_owner_commit::SpellLanePermit,
            super::super::quest_world_callback::QuestWorldToolContext,
            Option<&oteryn_gameplay_content::content::native_gameplay::NativeGameplayState>,
        )>,
        grizzly_action: Option<oteryn_gameplay_quests::quest::grizzly_adams::GrizzlyAction>,
        grizzly_boss: Option<(
            &super::super::spell_owner_commit::SpellLanePermit,
            grizzly_boss::GrizzlyBossEntryContext,
        )>,
        grizzly_party: Option<crate::foundation::PartySnapshot>,
        grizzly_gate: &G,
        grizzly_policy: Option<&FiniteProgressionPolicy<String, N>>,
        payment: Option<super::rotten_blood_access::RottenBloodAccessPayment>,
        reward_admission: Option<QuestRewardAdmission<'_>>,
        native: Option<super::native_observation::NativeQuestObservation<'_>>,
        world_handover: Option<(
            &super::super::spell_owner_commit::SpellLanePermit,
            super::super::world_event::Handover,
        )>,
        essence: Option<super::rotten_essence::RottenEssenceUse>,
        flame: Option<super::rotten_flame::RottenFlameUse>,
        source_action: Option<super::QuestSourceAction>,
    ) -> Result<QuestTransitionOutcome> {
        let reward_callbacks =
            oteryn_gameplay_quests::quest::reward_callbacks::resolved_callbacks(&catalogue)
                .map_err(|_| CharacterProgressionError::InvalidInput)?;
        let world_callbacks = oteryn_gameplay_quests::quest::world_callbacks::resolved_callbacks(&catalogue)
            .map_err(|_| CharacterProgressionError::InvalidInput)?;
        // Every quest writer holds this future, so the transaction stays on the heap.
        Box::pin(self.commit_quest_inner_resolved(
            authority,
            node,
            fence,
            request,
            Arc::clone(&catalogue),
            context,
            grizzly_action,
            grizzly_boss,
            grizzly_party,
            grizzly_gate,
            grizzly_policy,
            payment,
            reward_admission,
            native,
            world_handover,
            essence,
            flame,
            source_action,
            reward_callbacks,
            world_callbacks,
        ))
        .await
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "shared fenced transaction receives the already resolved immutable source catalogue"
    )]
    async fn commit_quest_inner_resolved<G: grizzly::GrizzlyPremiumGate, const N: usize>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        request: QuestTransitionRequest,
        catalogue: Arc<QuestStateCatalogue>,
        context: Option<(
            &super::super::spell_owner_commit::SpellLanePermit,
            super::super::quest_world_callback::QuestWorldToolContext,
            Option<&oteryn_gameplay_content::content::native_gameplay::NativeGameplayState>,
        )>,
        grizzly_action: Option<oteryn_gameplay_quests::quest::grizzly_adams::GrizzlyAction>,
        grizzly_boss: Option<(
            &super::super::spell_owner_commit::SpellLanePermit,
            grizzly_boss::GrizzlyBossEntryContext,
        )>,
        grizzly_party: Option<crate::foundation::PartySnapshot>,
        grizzly_gate: &G,
        grizzly_policy: Option<&FiniteProgressionPolicy<String, N>>,
        payment: Option<super::rotten_blood_access::RottenBloodAccessPayment>,
        reward_admission: Option<QuestRewardAdmission<'_>>,
        native: Option<super::native_observation::NativeQuestObservation<'_>>,
        world_handover: Option<(
            &super::super::spell_owner_commit::SpellLanePermit,
            super::super::world_event::Handover,
        )>,
        essence: Option<super::rotten_essence::RottenEssenceUse>,
        flame: Option<super::rotten_flame::RottenFlameUse>,
        source_action: Option<super::QuestSourceAction>,
        reward_callbacks: &[oteryn_gameplay_quests::quest::reward_callbacks::RewardCallback],
        world_callbacks: &[oteryn_gameplay_quests::quest::world_callbacks::Callback],
    ) -> Result<QuestTransitionOutcome> {
        use super::native_observation::NativeQuestObservation::Death;
        use oteryn_gameplay_quests::quest::source_deaths::{HARD_INCREMENT, HARD_UNLOCK};
        let arbaziloth_counter = matches!(&native, Some(Death(death, _))
            if matches!(&death.source, super::native_kills::NativeDeathSource::ArbazilothHard { .. })
                && matches!(request.transition_key.as_str(), HARD_INCREMENT | HARD_UNLOCK));
        let required_mint = oteryn_gameplay_quests::quest::completion_sets::required_mint_claim(
            &request.transition_key,
        )
        .map_err(|_| CharacterProgressionError::InvalidInput)?;
        if required_mint.is_some() && !matches!(request.cause, QuestCause::ClaimObligation(_)) {
            return Err(CharacterProgressionError::InvalidInput);
        }
        let hit_key = request
            .transition_key
            .starts_with(oteryn_gameplay_quests::quest::authored_bindings::hits::PREFIX);
        if hit_key != matches!(request.cause, QuestCause::NativeHit(_)) {
            return Err(CharacterProgressionError::InvalidInput);
        }
        // A caller-supplied command is not evidence of a native key-door opening.
        if request
            .transition_key
            .starts_with(oteryn_gameplay_quests::quest::authored_bindings::door_use::PREFIX)
            && native.is_none()
        {
            return Err(CharacterProgressionError::InvalidInput);
        }
        let timer_recipe = oteryn_gameplay_quests::quest::timers::recipe(&request.transition_key);
        if timer_recipe.is_some() != matches!(request.cause, QuestCause::ServerTimer(_)) {
            return Err(CharacterProgressionError::InvalidInput);
        }
        let native_key = hit_key
            || request
                .transition_key
                .starts_with(oteryn_gameplay_quests::quest::native_kills::PREFIX)
            || request
                .transition_key
                .starts_with(oteryn_gameplay_quests::quest::authored_bindings::door_use::PREFIX)
            || oteryn_gameplay_content::content::prepare_death_reward::is_prepare_death_transition(
                &request.transition_key,
            )
            || oteryn_gameplay_quests::quest::source_deaths::rule(&request.transition_key)
                .is_some()
            || oteryn_gameplay_quests::quest::native_kills::counter_for(&catalogue, &request.transition_key)
                .is_some();
        if native_key != native.is_some()
            || native
                .as_ref()
                .is_some_and(|death| !death.valid(&request, &catalogue))
        {
            return Err(CharacterProgressionError::InvalidInput);
        }
        // Personal objectives and NPC programmes have their own fenced writers.
        // A generic command or a caller-supplied death id is not native proof.
        if oteryn_gameplay_quests::quest::kill_objectives::binding(&request.transition_key)
            .is_some()
            || oteryn_gameplay_quests::quest::death_objectives::is_grave_boss(
                &request.transition_key,
            )
            || request
                .transition_key
                .starts_with("oteryn:quest-transition/native-kill/")
            || request.transition_key.starts_with("oteryn:quest-npc/")
            || request.transition_key.starts_with(oteryn_gameplay_quests::quest::capture_pickup::TRANSITION_PREFIX)
            || oteryn_gameplay_quests::quest::committed_actions::owns_transition(&request.transition_key)
        {
            return Err(CharacterProgressionError::InvalidInput);
        }
        if reward_callbacks.iter().any(|c| {
            c.participants.iter().enumerate().any(|(i, _)| {
                oteryn_gameplay_quests::quest::reward_callbacks::participant_key(&c.key, i)
                    == request.transition_key
            })
        }) {
            return Err(CharacterProgressionError::InvalidInput);
        }
        if oteryn_gameplay_quests::quest::world_callbacks::embedded_callbacks()
            .map_err(|_| CharacterProgressionError::InvalidInput)?
            .iter()
            .any(|callback| {
                // Ownership survives a caller renaming the synthetic transition.
                callback
                    .effects
                    .quest_completion
                    .as_ref()
                    .and_then(|completion| completion.child_quest())
                    .is_some_and(|quest| {
                        catalogue
                            .transition(&request.transition_key)
                            .is_some_and(|transition| {
                                transition.completes && transition.quest.as_str() == quest
                            })
                    })
                    || oteryn_gameplay_quests::quest::world_callbacks::completion_transition(
                        callback,
                    )
                    .is_some_and(|transition| transition.key == request.transition_key)
            })
        {
            return Err(CharacterProgressionError::InvalidInput);
        }
        let terrain_usage = catalogue
            .authored_bindings()
            .and_then(|bindings| {
                bindings
                    .quests
                    .iter()
                    .flat_map(|quest| &quest.stages)
                    .find_map(|stage| match &stage.trigger {
                        oteryn_gameplay_quests::quest::authored_bindings::Trigger::TerrainUse {
                            usage,
                        } if usage.key == request.transition_key => Some(usage.as_ref()),
                        _ => None,
                    })
            })
            .cloned();
        if (request
            .transition_key
            .starts_with(oteryn_gameplay_quests::quest::authored_bindings::terrain_use::PREFIX)
            && terrain_usage.is_none())
            || (terrain_usage.is_some() && !matches!(request.cause, QuestCause::Command(_)))
        {
            return Err(CharacterProgressionError::InvalidInput);
        }
        let board_usage = catalogue.authored_bindings().and_then(|bindings| {
            bindings
                .quests
                .iter()
                .flat_map(|quest| &quest.stages)
                .find_map(|stage| match &stage.trigger {
                    oteryn_gameplay_quests::quest::authored_bindings::Trigger::TaskBoardUse {
                        usage,
                    } if usage.key == request.transition_key => Some(usage.as_ref().clone()),
                    _ => None,
                })
        });
        if (request
            .transition_key
            .starts_with(oteryn_gameplay_quests::quest::authored_bindings::task_board_use::PREFIX)
            && board_usage.is_none())
            || (board_usage.is_some() && !matches!(request.cause, QuestCause::Command(_)))
        {
            return Err(CharacterProgressionError::InvalidInput);
        }
        let collection = catalogue
            .authored_bindings()
            .and_then(|bindings| {
                bindings
                    .quests
                    .iter()
                    .flat_map(|quest| &quest.stages)
                    .find_map(|stage| match &stage.trigger {
                        oteryn_gameplay_quests::quest::authored_bindings::Trigger::Collect {
                            collection,
                        } if collection.key == request.transition_key => Some(collection.as_ref()),
                        _ => None,
                    })
            })
            .cloned();
        let reward_callback = reward_callbacks
            .iter()
            .find(|c| c.key == request.transition_key)
            .cloned();
        if reward_callback
            .as_ref()
            .is_some_and(|c| c.blessing_purchase.is_some())
        {
            return Err(CharacterProgressionError::InvalidInput);
        }
        if reward_callback
            .as_ref()
            .and_then(|c| c.map_mark.as_ref())
            .is_some_and(|mark| !mark.valid())
        {
            return Err(CharacterProgressionError::InvalidInput);
        }
        let script_credit =
            oteryn_gameplay_quests::quest::quest_scripts::credits(&request.transition_key);
        let nearby_credit = context.is_none()
            && source_action.is_none()
            && matches!(request.cause, QuestCause::NearbyUse(_))
            && world_callbacks.iter().any(|callback| {
                callback.key == request.transition_key
                    && (script_credit
                        || callback.effects.credit_radius.is_some()
                        || callback.effects.gathering.is_some()
                        || callback.effects.blast_room.is_some())
            });
        // A registered script credit carries its own occurrence instead of a physical interaction.
        // The exact canonical transition must still match the registered owner.
        if let Some(transition) = catalogue.transition(&request.transition_key) {
            oteryn_gameplay_quests::quest::admission_binding::validate_resolved_world(
                &catalogue,
                transition,
                context.is_some() || (script_credit && nearby_credit),
                world_callbacks,
            )
            .map_err(|_| CharacterProgressionError::InvalidInput)?;
        }
        let shared_entrance = context.is_some()
            && world_callbacks.iter().any(|callback| {
                callback.key == request.transition_key
                    && (oteryn_gameplay_quests::quest::dreamer_fire_bug::shared_input(callback)
                        || oteryn_gameplay_quests::quest::dreamer_carrot::shared_input(callback))
                    && matches!(
                        (callback.trigger, request.cause),
                        (
                            oteryn_gameplay_quests::quest::world_callbacks::Trigger::Use,
                            QuestCause::Use(_)
                        ) | (
                            oteryn_gameplay_quests::quest::world_callbacks::Trigger::StepIn,
                            QuestCause::Step(_)
                        )
                    )
            })
            && catalogue
                .transition(&request.transition_key)
                .is_some_and(|transition| {
                    oteryn_gameplay_quests::quest::dreamer_fire_bug::shared_transition(transition)
                        || oteryn_gameplay_quests::quest::dreamer_carrot::shared_transition(
                            transition,
                        )
                });
        if (request.transition_key == oteryn_gameplay_quests::quest::dreamer_fire_bug::IGNITE
            || request.transition_key == oteryn_gameplay_quests::quest::dreamer_carrot::KEY)
            != shared_entrance
        {
            return Err(CharacterProgressionError::InvalidInput);
        }
        let shared_offering = context.is_some()
            && matches!(request.cause, QuestCause::Use(_))
            && world_callbacks.iter().any(|callback| {
                callback.key == request.transition_key
                    && oteryn_gameplay_quests::quest::world_callbacks::shared_offerings::registered_callback(callback)
            })
            && catalogue.transition(&request.transition_key).is_some_and(
                oteryn_gameplay_quests::quest::world_callbacks::shared_offerings::registered_transition,
            );
        let shared_ritual = context.is_some()
            && matches!(request.cause, QuestCause::Use(_))
            && world_callbacks.iter().any(|callback| {
                callback.key == request.transition_key
                    && callback.effects.shared_ritual.is_some()
                    && catalogue.transition(&request.transition_key).is_some_and(|transition| {
                        oteryn_gameplay_quests::quest::world_callbacks::primary_transition(callback)
                            .is_ok_and(|expected| expected == *transition)
                    })
            });
        let awash_pump = context.is_some() && world_callbacks.iter().any(|callback| {
            callback.key == request.transition_key
                && oteryn_gameplay_quests::quest::world_contributions::pump_coal(callback).is_some()
        });
        if reward_callback.is_none()
            && !awash_pump
            && world_handover.is_none()
            && !shared_entrance
            && !shared_offering
            && !shared_ritual
            && catalogue
                .transition(&request.transition_key)
                .is_some_and(|t| t.effects.is_empty() && !t.completes)
        {
            return Err(CharacterProgressionError::InvalidInput);
        }
        let reward_achievement =
            super::super::reward_claim_mint::quest::prepare_achievement(reward_callback.as_ref())
                .map_err(|_| CharacterProgressionError::InvalidInput)?;
        if (request.transition_key
            == super::super::world_event::changes::counters::benevola::HANDOVER)
            != matches!(world_handover, Some((_, super::super::world_event::Handover::Benevola(_))))
            || request.transition_key.starts_with(oteryn_gameplay_quests::quest::autumn_vintage::PREFIX)
            != matches!(&world_handover, Some((_, super::super::world_event::Handover::Vintage(input))) if input.transition() == request.transition_key)
        {
            return Err(CharacterProgressionError::InvalidInput);
        }
        if matches!(request.cause, QuestCause::GroundAdd(_))
            || request.transition_key.starts_with(oteryn_gameplay_quests::quest::world_callbacks::ground_add::TRANSITION_PREFIX)
        {
            return Err(CharacterProgressionError::InvalidInput);
        }
        let source_key = request
            .transition_key
            .starts_with(oteryn_gameplay_quests::quest::soul_war::source_items::TRANSITION_PREFIX)
            || catalogue
                .transition(&request.transition_key)
                .is_some_and(|transition| {
                    transition.quest == oteryn_gameplay_quests::quest::soul_war::source_items::QUEST
                });
        let area_key = request
            .transition_key
            .starts_with(oteryn_gameplay_quests::quest::rotten_blood::area_icons::PREFIX)
            || catalogue
                .transition(&request.transition_key)
                .is_some_and(|t| {
                    t.quest == oteryn_gameplay_quests::quest::rotten_blood::area_icons::QUEST
                });
        let soul_input = matches!(&source_action, Some(super::QuestSourceAction::SoulWar(_)));
        let soul_step = match &source_action {
            Some(super::QuestSourceAction::SoulWar(input)) => match input.as_ref() {
                super::soul_war_source::SoulWarSourceAction::Step(step) => {
                    context.as_ref().is_some_and(|(_, context, native)| {
                        native.is_none() && step.matches_context(context)
                    })
                }
                _ => false,
            },
            _ => false,
        };
        let area_input = matches!(
            &source_action,
            Some(super::QuestSourceAction::RottenArea(_))
        );
        if source_key != soul_input
            || area_key != area_input
            || source_action
                .as_ref()
                .is_some_and(|input| input.request(&fence).ok().as_ref() != Some(&request))
            || matches!(
                &source_action,
                Some(super::QuestSourceAction::SoulWar(input))
                    if matches!(input.as_ref(), super::soul_war_source::SoulWarSourceAction::Step(_))
            ) && !soul_step
            || matches!(request.cause, QuestCause::SourceStep(_)) != soul_step
            || matches!(request.cause, QuestCause::NearbyUse(_)) != nearby_credit
            || matches!(request.cause, QuestCause::MonsterStep(_))
            || oteryn_gameplay_quests::quest::world_callbacks::escort::rules()
                .map_err(|_| CharacterProgressionError::InvalidInput)?
                .iter().any(|rule| rule.transition == request.transition_key)
            || matches!(request.cause, QuestCause::SourceThink(_)) && !area_input
            || source_action.is_some()
                && ((context.is_some() && !soul_step)
                    || payment.is_some()
                    || essence.is_some()
                    || flame.is_some())
        {
            return Err(CharacterProgressionError::InvalidInput);
        }
        // A bare callback key/context must not manufacture a prepared boss phase.
        // The closed native flame caller is mounted separately after its real USE RED.
        let flame_key = request
            .transition_key
            .starts_with(oteryn_gameplay_quests::quest::rotten_blood::flames::PREFIX)
            || catalogue.transition(&request.transition_key).is_some_and(
                oteryn_gameplay_quests::quest::rotten_blood::flames::source_only_transition,
            );
        if flame_key != flame.is_some()
            || flame
                .as_ref()
                .is_some_and(|input| input.request(&fence).ok().as_ref() != Some(&request))
            || flame.is_some() && (context.is_none() || payment.is_some() || essence.is_some())
        {
            return Err(CharacterProgressionError::InvalidInput);
        }
        // The specialised owner evaluates these computed rules under the locked snapshot.
        // A generic NPC transition cannot bypass the action/cause validation.
        let grizzly_key = request
            .transition_key
            .starts_with("oteryn:quest-transition/grizzly/");
        if grizzly_key != grizzly_action.is_some()
            || matches!(
                grizzly_action,
                Some(oteryn_gameplay_quests::quest::grizzly_adams::GrizzlyAction::EnterBoss(_))
            ) != grizzly_boss.is_some()
            || matches!(
                grizzly_action,
                Some(
                    oteryn_gameplay_quests::quest::grizzly_adams::GrizzlyAction::KillCreature { .. }
                        | oteryn_gameplay_quests::quest::grizzly_adams::GrizzlyAction::BossKill { .. }
                )
            ) != grizzly_party.is_some()
            || grizzly_action.as_ref().is_some_and(|action| {
                action.transition_key() != request.transition_key
                    || !grizzly::valid_cause(action, request.cause)
            })
        {
            return Err(CharacterProgressionError::InvalidInput);
        }
        // A paid-access state change must be composed with the existing fee
        // owner; the public generic Quest entry point cannot grant it for free.
        if (request.transition_key == oteryn_gameplay_quests::quest::rotten_blood::PURCHASE_ACCESS)
            != payment.is_some()
        {
            return Err(CharacterProgressionError::InvalidInput);
        }
        let native_claim = reward_callback
            .as_ref()
            .is_some_and(|callback| callback.world_claim.is_some());
        if native_claim && (context.is_none() || !matches!(request.cause, QuestCause::Use(_))) {
            return Err(CharacterProgressionError::InvalidInput);
        }
        let essence_key = oteryn_gameplay_quests::quest::rotten_blood::essences()
            .iter()
            .any(|source| source.transition == request.transition_key);
        if essence_key != essence.is_some()
            || (payment.is_some() && essence.is_some())
            || essence
                .as_ref()
                .is_some_and(|input| input.request(&fence).ok().as_ref() != Some(&request))
        {
            return Err(CharacterProgressionError::InvalidInput);
        }
        let callback = if context.is_some() && !native_claim && !soul_step {
            Some(
                world_callbacks
                    .iter()
                    .find(|c| c.key == request.transition_key)
                    .cloned()
                    .ok_or(CharacterProgressionError::InvalidInput)?,
            )
        } else {
            None
        };
        let legacy_world_claim = callback
            .as_ref()
            .map(oteryn_gameplay_quests::quest::world_callbacks::legacy_world_claim)
            .transpose()
            .map_err(|_| CharacterProgressionError::InvalidInput)?
            .flatten();
        let world_reward = callback.as_ref().is_some_and(|c| c.has_item_reward());
        let world_disguise = callback.as_ref().is_some_and(|c| {
            c.effects.requires_item_disguise.is_some()
                || c.key == oteryn_gameplay_quests::quest::make_believe::CULT_PORTAL
        });
        let step_world_reward = callback
            .as_ref()
            .is_some_and(|c| c.has_fenced_step_reward());
        if (reward_callback.is_some() || world_reward || world_disguise)
            != reward_admission.is_some()
            || (world_disguise && !matches!(request.cause, QuestCause::Step(_)))
            || (reward_callback.is_some()
                && !matches!(request.cause, QuestCause::Command(_))
                && !native_claim)
            || (world_reward
                && !((matches!(request.cause, QuestCause::Use(_)) && !step_world_reward)
                    || (matches!(request.cause, QuestCause::Step(_)) && step_world_reward)))
        {
            return Err(CharacterProgressionError::InvalidInput);
        }
        if callback
            .as_ref()
            .is_some_and(|callback| callback.item_reward.is_some())
            && reward_admission.is_some_and(|a| {
                a.fee_payment.is_some()
                    || a.actor_conditions.is_some()
                    || a.carried_use.is_some()
                    || a.creature_use.is_some()
                    || a.peer_use.is_some()
            })
        {
            return Err(CharacterProgressionError::InvalidInput);
        }
        let scenario_binding = super::super::world_event::scenario::binding(&request.transition_key)?;
        if scenario_binding.is_some() && context.is_none() && reward_admission.is_none() {
            return Err(CharacterProgressionError::InvalidInput);
        }
        let lionheart = super::hero_of_bounac::prepare(&request)
            .map_err(|_| CharacterProgressionError::InvalidInput)?;
        let wayfarer = super::wrath_sleeping_dragon::prepare(&request)
            .map_err(|_| CharacterProgressionError::InvalidInput)?;
        let journal_achievement = super::world_change_journal_rewards::prepare(&request)
            .map_err(|_| CharacterProgressionError::InvalidInput)?;
        let achievement = super::super::quest_monk_rewards::prepare(callback.as_ref())
            .map_err(|_| CharacterProgressionError::InvalidInput)?;
        let mount_achievement = super::super::quest_mount_rewards::prepare(callback.as_ref())
            .map_err(|_| CharacterProgressionError::InvalidInput)?;
        let dance_achievement = super::super::quest_unnatural_selection::prepare(callback.as_ref())
            .map_err(|_| CharacterProgressionError::InvalidInput)?;
        // Native rules require a world occurrence even if a caller renames the
        // transition. Inspect the effects, not only the authored callback key.
        let native_world_rule =
            catalogue
                .transition(&request.transition_key)
                .is_some_and(|transition| {
                    transition.effects.iter().any(|effect| {
                        matches!(
                            effect.effect,
                            oteryn_gameplay_quests::quest::QuestEffectKind::Native(_)
                        )
                    })
                });
        // Value-bearing or context-dependent callbacks cannot use a weaker generic caller.
        if context.is_none()
            && (native_world_rule
                || world_callbacks.iter().any(|callback| {
                    callback.key == request.transition_key
                        && (callback.requires_world_admission
                            || callback.opening_only
                            || callback.has_ground_stack_requirements()
                            || callback.operation_count() != 0
                            || !callback.offerings.is_empty()
                            || callback.item_on_target.is_some()
                            || callback.world_change.is_some()
                            || callback.minimum_level.is_some()
                            || callback.requires_live_premium()
                            || callback.admission.is_some()
                            || callback.character_requirements.is_some()
                            || !callback.required_completed_quests.is_empty()
                            || callback.experience.is_some()
                            || callback.monk_reward.is_some()
                            || callback.native_rule.is_some()
                            || callback.has_item_reward()
                            || callback.disguise.is_some()
                            || !callback.present.is_empty()
                            || !callback.required_travel.is_empty()
                            || callback.effects.outfit_reward.is_some()
                            || callback.effects.scene.is_some()
                            || callback.effects.requires_item_disguise.is_some()
                            || callback.effects.restore_disguise)
                }))
        {
            return Err(CharacterProgressionError::InvalidInput);
        }
        if fence.character_lease_generation == 0
            || !native.as_ref().map_or_else(
                || {
                    matches!(fence.runtime_scope, RuntimeScopeRefV1::Channel { .. })
                        || essence.is_some()
                        || source_action.is_some()
                        || nearby_credit
                },
                |death| death.permits_scope(&fence),
            )
            || !valid_quest_key(&request.transition_key)
        {
            return Err(CharacterProgressionError::InvalidInput);
        }
        // §5.3: a command cause belongs to the fenced GameSession; a still-pending one after a
        // same-GameSession reconnect commits with the current generation, and a replaced
        // session's command is refused. A Makeshift USE can be recovered from
        // an earlier session after proving the immutable consume below.
        let owed_request = super::collect_outcome::owed_request();
        let makeshift_recovery = matches!(request.cause, QuestCause::Use(_))
            && oteryn_gameplay_quests::quest::reward_callbacks::makeshift_item_transition(
                &request.transition_key,
            )
            .is_some();
        if owed_request.is_none()
            && !makeshift_recovery
            && let QuestCause::Command(command)
            | QuestCause::Use(command)
            | QuestCause::Step(command) = request.cause
            && command.game_session_id() != fence.game_session_id
        {
            return Err(CharacterProgressionError::AuthorityRejected);
        }
        let mut binding = payment.as_ref().map_or_else(
            || request_binding(fence.character_id, &request),
            |payment| payment.binding(fence.character_id),
        );
        if let Some((_, handover)) = &world_handover {
            match handover {
                super::super::world_event::Handover::Benevola(input) => input.bind(&mut binding)?,
                super::super::world_event::Handover::Vintage(input) => input.bind(&mut binding)?,
            }
        }
        if let Some(input) = &essence {
            binding = input.binding(fence.character_id, &request);
        }
        if let Some(input) = &source_action {
            binding = input.binding(fence.character_id, &request);
        }
        if let Some(input) = &flame {
            binding = input.binding(fence.character_id);
        }
        if let Some(action) = &grizzly_action {
            grizzly::bind_action(&mut binding, action);
        }
        if let Some((_, context)) = &grizzly_boss {
            grizzly_boss::bind_context(&mut binding, context)?;
            if grizzly_action
                != Some(
                    oteryn_gameplay_quests::quest::grizzly_adams::GrizzlyAction::EnterBoss(
                        context.boss_id,
                    ),
                )
            {
                return Err(CharacterProgressionError::InvalidInput);
            }
        }
        if let Some(death) = &native {
            death.bind(&mut binding)?;
        }
        super::world_change_journal_rewards::bind(&mut binding, journal_achievement.as_ref())?;
        if let Some(source) = &grizzly_party {
            grizzly::bind_party(&mut binding, source)?;
        }
        if let Some((_, context, _)) = &context
            && !soul_step
        {
            // A legacy World claim keeps main's cold-replay identity.
            if legacy_world_claim.is_some() {
                super::storage::bind_world_context(
                    &mut binding,
                    &context.without_actor_movement(),
                    callback.as_ref(),
                )?;
            } else {
                super::storage::bind_world_context(&mut binding, context, callback.as_ref())?;
            }
        }
        let reward_root = self.clone();
        std::sync::LazyLock::force(&WRITER);
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        let node = node.clone();
        let mut context = (
            context,
            grizzly_gate,
            grizzly_boss,
            grizzly_policy,
            reward_admission,
            world_handover,
        );
        let quest_root = self.clone();
        self.issue_semantic_pass_in_turn()
            .await?
            .run_with_context(&mut context, move |holder, deadline, (context, grizzly_gate, grizzly_boss, grizzly_policy, reward_admission, world_handover)| {
                Box::pin(async move {
                    let mut request = request;
                    let mut native = native;
                    let mut binding = binding;
                    let character = fence.character_id;
                    let mut reward_tuple=None;
                    let mut tx = if reward_admission.is_some()
                        || callback.as_ref().is_some_and(|world| world.effects.floor_reward.is_some()) {
                        let typed=begin_type2_transaction(holder,deadline).await?;
                        reward_tuple=Some(typed.tuple());
                        typed.into_inner()
                    } else if payment.is_some() || essence.is_some() || flame.is_some() || source_action.is_some() {

                        // The fee owner's activation fence is the first database
                        // read, before even recovery or admission statements.
                        let mut tx = begin_type2_transaction(holder, deadline).await?;
                        assert_recovery_fence(&mut tx,&recovery).await?;
                        lock_admission_relations(&mut tx).await?;
                        lock_receipt_key(&mut tx,character,&request).await?;
                        if let Some(row)=load_receipt(&mut tx,character,&request).await? {
                            if row.try_get::<Vec<u8>,_>("request_binding")? != binding {
                                return Ok(Err(CharacterProgressionError::ConflictingOccurrence));
                            }
                            let receipt=decode_receipt(&row)?;
                            tx.commit(deadline).await?;
                            return Ok(Ok(QuestTransitionOutcome::AlreadyCommitted(receipt)));
                        }
                        match super::rotten_essence::assert_fence(&mut tx,&fence,&node,essence.is_some() || soul_input).await? {
                            Ok(_) => {}, Err(error) => return Ok(Err(error)),
                        }
                        if let Some(input)=&flame
                            && !super::rotten_flame::admit(&mut tx,fence,input).await? {
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                        if let Some(payment)=&payment
                            && !super::rotten_blood_access::consume(&mut tx,fence,payment).await? {
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                        if let Some(input)=&essence
                            && !super::rotten_essence::consume(&mut tx,fence,input).await? {
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                        if let Some(super::QuestSourceAction::SoulWar(input))=&source_action
                            && !soul_step
                            && !super::soul_war_source::consume(&mut tx,fence,&node,input).await? {
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                        if let Some(super::QuestSourceAction::RottenArea(input))=&source_action
                            && !input.validate_current_in_transaction(&mut tx,fence).await? {
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                        tx.into_inner()
                    } else {
                        begin_semantic_transaction(holder, deadline).await?
                    };
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    let owed_row = if let Some(owed) = &owed_request {
                        match super::collect_outcome::lock(&mut tx, character.as_bytes(), owed).await? {
                            Some(row) if row.state == 3 => {
                                return Ok(Ok(super::stage_refusal::at_exit(&request)));
                            }
                            Some(row) => Some(row),
                            None => return Ok(Err(CharacterProgressionError::InvalidInput)),
                        }
                    } else {
                        None
                    };
                    if arbaziloth_counter {
                        // One death may own either counter receipt. Lock both possible
                        // keys in the same order before testing historical replay.
                        let candidates = [HARD_INCREMENT, HARD_UNLOCK].map(|key| QuestTransitionRequest {
                            transition_key: key.into(),
                            cause: request.cause,
                        });
                        for candidate in &candidates {
                            lock_receipt_key(&mut tx, character, candidate).await?;
                        }
                        for candidate in &candidates {
                            if let Some(row) = load_receipt(&mut tx, character, candidate).await? {
                                let mut expected = request_binding(character, candidate);
                                let Some(Death(death, _)) = &native else {
                                    return Err(DurabilityError::InvalidStoredState);
                                };
                                if let Err(error) = death.bind(&mut expected) {
                                    return Ok(Err(error));
                                }
                                if row.try_get::<Vec<u8>, _>("request_binding")? != expected {
                                    return Ok(Err(CharacterProgressionError::ConflictingOccurrence));
                                }
                                let committed = decode_receipt(&row)?;
                                commit_semantic_transaction(tx, deadline).await?;
                                return Ok(Ok(QuestTransitionOutcome::AlreadyCommitted(committed)));
                            }
                        }
                    } else {
                        lock_receipt_key(&mut tx, character, &request).await?;
                    }
                    // The MINT cause precedes the Character root, matching the item owner.
                    if reward_callback.as_ref().is_some_and(|c|c.give.is_some() || c.weighted_exchange.is_some())
                        && let QuestCause::Command(command) | QuestCause::Use(command)=request.cause {
                        super::super::reward_claim_mint::lock_cause(&mut tx,command).await?;
                    }
                    if callback.as_ref().is_some_and(|c|c.has_item_reward())
                        && let QuestCause::Use(command) | QuestCause::Step(command)=request.cause {
                        super::super::reward_claim_mint::lock_cause(&mut tx,command).await?;
                    }
                    if !arbaziloth_counter
                        && let Some(row) = load_receipt(&mut tx, character, &request).await? {
                        if row.try_get::<Vec<u8>, _>("request_binding")? != binding {
                            return Ok(Err(CharacterProgressionError::ConflictingOccurrence));
                        }
                        let mut committed = decode_receipt(&row)?;
                        if request.transition_key == WRITER.hoard
                            && let QuestCause::Use(command) = request.cause {
                            let envelope: Option<Vec<u8>> = sqlx::query_scalar(
                                "SELECT a.envelope FROM game_reward_claim_mint_receipts m
                                 JOIN game_item_audit_outbox a USING(event_id, transaction_id, envelope_sha256)
                                 WHERE m.game_session_id=encode($1,'hex')::uuid AND m.command_id=$2::text::numeric
                                   AND m.character_id=encode($3,'hex')::uuid"
                            ).bind(command.game_session_id().as_bytes().as_slice())
                             .bind(command.command_id().get().to_string())
                             .bind(character.as_bytes().as_slice()).fetch_optional(&mut *tx).await?;
                            // Historical receipt replay remains possible after audit retention expires.
                            if let Some(wire) = envelope {
                                let (_, mint) = super::super::reward_claim_mint_audit::decode_reward_claim_mint_envelope(&wire)
                                    .map_err(|_| DurabilityError::InvalidStoredState)?;
                                let definition = mint.after.and_then(|item| item.definition)
                                    .ok_or(DurabilityError::InvalidStoredState)?;
                                committed.hoard_reward = Some(definition.production_key);
                            }
                        }
                        commit_semantic_transaction(tx, deadline).await?;
                        return Ok(Ok(QuestTransitionOutcome::AlreadyCommitted(committed)));
                    }
                    if grizzly_action.is_some() {
                        match grizzly::load_refusal(&mut tx, character, &request, &binding).await? {
                            Ok(Some(refusal)) => {
                                commit_semantic_transaction(tx, deadline).await?;
                                return Ok(Ok(QuestTransitionOutcome::Refused(refusal)));
                            }
                            Err(error) => return Ok(Err(error)),
                            Ok(None) => {}
                        }
                    }
                    let Some(transition) = catalogue.transition(&request.transition_key) else {
                        return Ok(Err(CharacterProgressionError::InvalidInput));
                    };
                    if let Some(expected) = oteryn_gameplay_quests::quest::reward_callbacks::makeshift_item_transition(&transition.key) {
                        let QuestCause::Use(command) = request.cause else {
                            return Ok(Err(CharacterProgressionError::InvalidInput));
                        };
                        if expected != *transition {
                            return Ok(Err(CharacterProgressionError::InvalidInput));
                        }
                        let proven: bool = sqlx::query_scalar(
                            "SELECT game_makeshift_item_quest_proven(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric,$4)"
                        ).bind(character.as_bytes().as_slice())
                         .bind(command.game_session_id().as_bytes().as_slice())
                         .bind(command.command_id().get().to_string())
                         .bind(&transition.key).fetch_one(&mut *tx).await?;
                        if !proven {
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                    }
                    let personal_event_dialogue = reward_callback.as_ref().is_some_and(|row| {
                        matches!(request.cause, QuestCause::Command(_))
                            && (oteryn_gameplay_quests::quest::world_change_journals::lumberjack_dialogue(row)
                                || oteryn_gameplay_quests::quest::world_change_journals::kingsday_greeting(row)
                                || oteryn_gameplay_quests::quest::authored_bindings::wyda_blood_herb_opening(row)
                                || oteryn_gameplay_quests::quest::authored_bindings::bored_witch_exchange(row))
                            && oteryn_gameplay_quests::quest::reward_callbacks::primary_transition(row)
                                .is_ok_and(|expected| expected == *transition)
                    });
                    if transition.quest == LUMBERJACK_QUEST
                        && ((personal_event_dialogue && request.transition_key.ends_with(WRITER.chip))
                            || request.transition_key == WRITER.clearing)
                        && !super::super::world_event::change_active(&mut tx, fence.runtime_scope.world_id(), LUMBERJACK_PROGRAM).await? {
                        return Ok(Ok(super::stage_refusal::at_exit(&request)));
                    }
                    // The king records the greeting only while his celebration is open.
                    if personal_event_dialogue
                        && reward_callback.as_ref().is_some_and(
                            oteryn_gameplay_quests::quest::world_change_journals::kingsday_greeting,
                        )
                        && !super::super::world_event::change_active(
                            &mut tx,
                            fence.runtime_scope.world_id(),
                            oteryn_gameplay_quests::quest::world_change_journals::KINGSDAY_PROGRAM,
                        ).await? {
                        return Ok(Ok(super::stage_refusal::at_exit(&request)));
                    }
                    if !personal_event_dialogue && unavailable_personal_event(transition, request.cause, context.is_some(), callback.as_ref(),
                        matches!(native.as_ref(), Some(super::native_observation::NativeQuestObservation::Death(..)))) {
                        return Ok(Ok(QuestTransitionOutcome::Refused(QuestRefusal::NotSupported)));
                    }
                    let arena = if transition.quest == oteryn_gameplay_quests::quest::arena_completion::QUEST && transition.completes {
                        Some(oteryn_gameplay_quests::quest::arena_completion::rule().map_err(|_| DurabilityError::InvalidStoredState)?)
                    } else { None };
                    // Premium's shared latch precedes the Character root lock. Historical
                    // receipts above replay without evaluating current entrance eligibility.
                    let carrot = callback.as_ref().is_some_and(oteryn_gameplay_quests::quest::dreamer_carrot::shared_input);
                    let mut entrance_premium_denied = false;
                    if callback.as_ref().is_some_and(|c| c.requires_live_premium()) || arena.is_some_and(|rule| rule.requires_premium)
                        || super::authored_admission::requires_premium(
                            &catalogue,
                            transition,
                            reward_callback.is_some() && matches!(request.cause, QuestCause::Command(_)),
                        ) {
                        let account: String = sqlx::query_scalar(
                            "SELECT account_id::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid"
                        ).bind(character.as_bytes().as_slice()).fetch_one(&mut *tx).await?;
                        if !grizzly_gate.task_permitted(&mut tx, uuid_text(&account)?).await? {
                            if !carrot { return Ok(Ok(super::stage_refusal::at_exit(&request))); }
                            entrance_premium_denied = true;
                        }
                    }
                    let progress_gate = oteryn_gameplay_quests::quest::shared_switches::gate(&request.transition_key)
                        .filter(|gate| gate.progress.is_some());
                    if progress_gate.is_some() {
                        let Some((_, _, Some(native))) = context.as_ref() else {
                            return Ok(Err(CharacterProgressionError::InvalidInput));
                        };
                        super::super::character_equipment::assert_current_equipment_in_transaction(
                            &mut tx, &recovery, &node, &fence.item_fence(), None, native.source_digest(),
                        ).await.map_err(|_| DurabilityError::Unavailable)?;
                    }
                    let root = match super::rotten_essence::assert_fence(&mut tx, &fence, &node, essence.is_some() || soul_input).await? {
                        Ok(root) => root,
                        Err(error) => return Ok(Err(error)),
                    };
                    let transition = if arbaziloth_counter {
                        let Some(key) = super::native_kills::current_arbaziloth_counter(&mut tx, character, &catalogue).await? else {
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        };
                        let Some(Death(death, _)) = &mut native else {
                            return Err(DurabilityError::InvalidStoredState);
                        };
                        request.transition_key = key.into();
                        death.transition.clone_from(&request.transition_key);
                        binding = request_binding(character, &request);
                        if let Err(error) = death.bind(&mut binding) {
                            return Ok(Err(error));
                        }
                        catalogue.transition(key).ok_or(DurabilityError::InvalidStoredState)?
                    } else {
                        transition
                    };
                    if carrot {
                        let Some((permit,context,_))=context.as_ref() else {return Ok(Err(CharacterProgressionError::InvalidInput));};
                        if let Some(refusal)=super::super::quest_world_callback::carrot::eligibility(
                            &mut tx,permit,fence,context,!entrance_premium_denied).await? {
                            return Ok(Ok(QuestTransitionOutcome::Refused(refusal)));
                        }
                    }
                    if let Some(rule) = arena {
                        // Root lock serializes the arena owner, prerequisite and claim writers.
                        // All three fixed trophy identities use the existing Character claim index.
                        let ready: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_arena_matches WHERE character_id=encode($1,'hex')::uuid AND (body->>'completed')::int >= $2) AND (SELECT count(*) FROM game_reward_claims WHERE character_id=encode($1,'hex')::uuid AND claim_family='RewardClaim' AND claim_production_key=ANY($3::text[]))=3 AND EXISTS(SELECT 1 FROM game_character_quest_states WHERE character_id=encode($1,'hex')::uuid AND quest_key=$4 AND completed_character_revision IS NOT NULL)")
                            .bind(character.as_bytes().as_slice()).bind(i32::from(rule.completed_rank)).bind(&rule.trophy_claims).bind(&rule.prerequisite)
                            .fetch_one(&mut *tx).await?;
                        if !ready {
                            tx.rollback().await?;
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                    }
                    if let Some(recipe) = timer_recipe
                        && !server_timer::admit(&mut tx,fence,&request,recipe).await? {
                        return Ok(Ok(super::stage_refusal::at_exit(&request)));
                    }
                    if reward_callback.as_ref().is_some_and(|c| c.requires_premium)
                        || callback.as_ref().is_some_and(|c| oteryn_gameplay_quests::quest::world_change_journals::requires_premium(&c.key)) {
                        let account: String = sqlx::query_scalar(
                            "SELECT account_id::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid"
                        ).bind(character.as_bytes().as_slice()).fetch_one(&mut *tx).await?;
                        if !grizzly_gate.task_permitted(&mut tx, uuid_text(&account)?).await? {
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                    }
                    if let Some(callback) = &callback
                        && !super::super::quest_world_callback::completion_claims_are_current(&mut tx, fence, callback).await?
                    { return Ok(Ok(super::stage_refusal::at_exit(&request))); }
                    if let (Some(callback), Some((_, context, _))) = (&callback, &context)
                        && !super::super::quest_world_callback::party_is_current(&mut tx, &node, fence, callback, context).await?
                    { return Ok(Ok(super::stage_refusal::at_exit(&request))); }
                    if (reward_callback.as_ref().is_some_and(|c| c.requires_premium)
                        || callback.as_ref().and_then(|c| c.character_requirements.as_ref()).is_some_and(|requirements| requirements.premium))
                        && !super::super::quest_world_callback::character_requirements::premium_is_current(&mut tx, character, *grizzly_gate).await?
                    {
                        return Ok(Ok(super::stage_refusal::at_exit(&request)));
                    }
                    let id = character.as_bytes().as_slice();
                    let state = sqlx::query(
                        "SELECT character_revision::text, level, total_experience, \
                                profile_revision, ruleset_revision, content_revision, \
                                simulation_revision, evidence_revision, declaration_revision, \
                                policy_revision, reward_revision \
                           FROM game_character_progression_state \
                          WHERE character_id = encode($1,'hex')::uuid FOR UPDATE",
                    )
                    .bind(id)
                    .fetch_optional(&mut *tx)
                    .await?;
                    let Some(state) = state else {
                        return Ok(Err(CharacterProgressionError::MissingProgressionState));
                    };
                    // Freeze the concrete amount for both payment proofs and the XP obligation.
                    let mut reward_callback = reward_callback;
                    let mut reward_experience = transition.experience;
                    if let Some(row) = reward_callback.as_mut().filter(|row| row.experience_per_level) {
                        let Some(amount) = row.experience_at_level(state.try_get("level")?) else {
                            tx.rollback().await?;
                            return Ok(Ok(QuestTransitionOutcome::Refused(QuestRefusal::OutOfRange)));
                        };
                        row.experience = Some(amount);
                        row.experience_per_level = false;
                        reward_experience = row.experience;
                    }
                    // Reused from PC3 add7faf92: authoritative locked progression,
                    // after historical receipt lookup and before any fresh write.
                    if let Some(callback) = reward_callback.as_ref()
                        && let Some(minimum) = callback.minimum_level {
                        let maximum = callback.maximum_level.unwrap_or(u32::MAX);
                        if !(i64::from(minimum)..=i64::from(maximum)).contains(&state.try_get::<i64,_>("level")?) {
                            tx.rollback().await?;
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                    }
                    if owed_row.is_none()
                        && !super::authored_admission::permits_level(
                            &catalogue,
                            &transition.quest,
                            state.try_get("level")?,
                        )
                    {
                        tx.rollback().await?;
                        return Ok(Ok(super::stage_refusal::at_exit(&request)));
                    }
                    if numeric_u64(&state, "character_revision")? != root.revision {
                        return Err(DurabilityError::InvalidStoredState);
                    }
                    let content_revision: String = state.try_get("content_revision")?;
                    if !state_matches_root(&state, &root)
                        || content_revision != catalogue.content_revision()
                    {
                        return Ok(Err(CharacterProgressionError::ProgressionContextMismatch));
                    }
                    if let Some(requirements) = reward_callback.as_ref().and_then(|callback| callback.requirements.as_ref())
                        .or_else(|| callback.as_ref().and_then(|callback| callback.requirements.as_ref())) {
                        if state.try_get::<i64,_>("level")? < i64::from(requirements.min_level) {
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                        if requirements.premium {
                            let account: Vec<u8> = sqlx::query_scalar("SELECT uuid_send(account_id) FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
                                .bind(id).fetch_one(&mut *tx).await?;
                            let account: [u8;16] = account.try_into().map_err(|_|DurabilityError::InvalidStoredState)?;
                            if !grizzly_gate.task_permitted(&mut tx, account).await? {
                                return Ok(Ok(super::stage_refusal::at_exit(&request)));
                            }
                        }
                        if !requirements.owned_items.is_empty()
                            && !super::owned_items::holds(&mut tx,fence,&requirements.owned_items).await? {
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                        if !requirements.owned_cosmetics.is_empty()
                            && !super::owned_cosmetics::holds(&mut tx, fence.character_id,
                                reward_admission.as_ref().map(|admission| admission.native)
                                    .or_else(|| context.as_ref().and_then(|(_,_,native)|*native)),
                                &requirements.owned_cosmetics).await?
                        {
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                        // The Character root lock serializes every quest write for this owner.
                        // These existing completion facts remain read-only prerequisites.
                        if !requirements.completed_quests.is_empty() {
                            let completed: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_quest_states WHERE character_id=encode($1,'hex')::uuid AND quest_key=ANY($2::text[]) AND completed_character_revision IS NOT NULL")
                                .bind(id).bind(&requirements.completed_quests).fetch_one(&mut *tx).await?;
                            if completed != i64::try_from(requirements.completed_quests.len()).map_err(|_|DurabilityError::InvalidStoredState)? {
                                return Ok(Ok(super::stage_refusal::at_exit(&request)));
                            }
                        }
                    }
                    if owed_row.is_none()
                        && !matches!(&native, Some(Death(death, _)) if death.proves_authored_checkpoint(&catalogue))
                        && !super::authored_admission::prerequisites_hold(
                            &mut tx,
                            id,
                            &catalogue,
                            &transition.quest,
                        )
                        .await?
                    {
                        tx.rollback().await?;
                        return Ok(Ok(super::stage_refusal::at_exit(&request)));
                    }
                    if request.transition_key==oteryn_gameplay_quests::quest::rotten_blood::RESTORE_DOOR
                        && state.try_get::<i64, _>("level")? < i64::from(oteryn_gameplay_quests::quest::rotten_blood::REQUIRED_LEVEL)
                    {
                        return Ok(Ok(super::stage_refusal::at_exit(&request)));
                    }
                    // The existing ledger scopes non-counter event receipts to
                    // the World/server save. Capture that scope before its active
                    // gate and fence publication against a concurrent save switch.
                    let scenario_progress = if let Some(binding) = &scenario_binding {
                        if !binding.matches(&transition.quest, transition.completes, transition.world_change.as_deref()) {
                            return Err(DurabilityError::InvalidStoredState);
                        }
                        let progress = binding.admit(&mut tx, fence.runtime_scope.world_id(), id).await?;
                        let Some(progress) = progress else {
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        };
                        Some(progress)
                    } else { None };
                    let save_event_epoch = if let Some(progress) = &scenario_progress {
                        Some(progress.epoch.clone())
                    } else if transition.world_change.as_deref().is_some_and(|change|
                        oteryn_gameplay_world_change::counter::CounterKind::from_key(change).is_none()) {
                        let epoch: Option<String> = sqlx::query_scalar("SELECT reset_epoch::text FROM game_world_reset_active WHERE world_id=encode($1,'hex')::uuid")
                            .bind(fence.runtime_scope.world_id().as_bytes().as_slice()).fetch_optional(&mut *tx).await?;
                        let Some(epoch) = epoch else {
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        };
                        Some(epoch)
                    } else { None };
                    // An owed save-scoped Collect pays only into the World save that decided it.
                    if let (Some(row), Some(epoch)) = (&owed_row, &save_event_epoch) {
                        let same_world = match row.origin_world_id.as_deref() {
                            Some(world) => uuid_text(world)?.as_slice() == fence.runtime_scope.world_id().as_bytes().as_slice(),
                            None => false,
                        };
                        if !same_world || row.origin_reset_epoch.as_deref() != Some(epoch.as_str()) {
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                    }
                    let mut inactive_outcome = None;
                    if scenario_progress.is_none() && let Some(change) = transition.world_change.as_deref() {
                        let active = if change.starts_with("raid:") {
                            super::super::raid_runner::quest_raid_is_active(&mut tx, &fence, change).await?
                        } else if change == oteryn_gameplay_quests::quest::shared_world_progress::PERSONAL_SERVER_SAVE_SCOPE {
                            // This scope is private to an explicit daily Quest
                            // profile; it must not activate global event/travel gates.
                            if !catalogue.save_event_restart(&transition.quest).is_some_and(|restart|
                                restart.world_change.as_deref() == Some(change)) {
                                false
                            } else {
                                let current: Option<String> = sqlx::query_scalar("SELECT a.reset_epoch::text FROM game_world_reset_active a WHERE a.world_id=encode($1,'hex')::uuid AND a.reset_epoch>0 AND NOT EXISTS(SELECT 1 FROM game_world_reset_jobs j WHERE j.world_id=a.world_id AND j.phase='RETIRING') FOR SHARE OF a")
                                    .bind(fence.runtime_scope.world_id().as_bytes().as_slice()).fetch_optional(&mut *tx).await?;
                                current.is_some() && current.as_deref() == save_event_epoch.as_deref()
                            }
                        } else {
                            super::super::world_event::change_active(&mut tx, fence.runtime_scope.world_id(), change).await?
                        };
                        if !active {
                            let Some(exchange) = reward_callback.as_ref().and_then(|c| c.weighted_exchange.as_ref())
                                .filter(|e| e.world_change.as_deref() == Some(change) && e.inactive_outcome.is_some())
                            else { return Ok(Ok(super::stage_refusal::at_exit(&request))); };
                            if !inactive_exchange::available(&mut tx, fence, &transition.key, save_event_epoch.as_deref()).await? {
                                return Ok(Ok(super::stage_refusal::at_exit(&request)));
                            }
                            inactive_outcome = exchange.inactive_outcome;
                        }
                    }
                    // The Character root lock serializes competing commands. An exact
                    // replay returned above even if this World occurrence has since ended.
                    if inactive_outcome.is_none() && let Some(change) = reward_callback.as_ref()
                        .and_then(|row| row.weighted_exchange.as_ref())
                        .and_then(|exchange| exchange.world_change.as_deref())
                    {
                        if transition.world_change.as_deref() != Some(change) {
                            return Ok(Err(CharacterProgressionError::InvalidInput));
                        }
                        let Some(epoch) = &save_event_epoch else {
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        };
                        let claimed: bool = sqlx::query_scalar(
                            "SELECT EXISTS(SELECT 1 FROM game_character_event_quest_progress \
                             WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=$2::text::numeric \
                               AND character_id=encode($3,'hex')::uuid AND quest_key=$4 AND transition_key=$5)")
                            .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
                            .bind(epoch).bind(id).bind(&transition.quest).bind(&transition.key)
                            .fetch_one(&mut *tx).await?;
                        if claimed {
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                    }
                    let pending: bool = sqlx::query_scalar(
                        "SELECT EXISTS (SELECT 1 FROM game_character_pending_respawns \
                          WHERE character_id = encode($1,'hex')::uuid)",
                    )
                    .bind(id)
                    .fetch_one(&mut *tx)
                    .await?;
                    if pending {
                        return Ok(Err(CharacterProgressionError::RespawnPending));
                    }
                    let obligation = match request.cause {
                        QuestCause::ClaimObligation(claim) => Some(claim),
                        _ => None,
                    };
                    if let Some(claim) = obligation {
                        let row = sqlx::query(
                            "SELECT character_id::text, transition_key, state \
                               FROM game_character_quest_obligations \
                              WHERE claim_game_session_id = encode($1,'hex')::uuid \
                                AND claim_command_id = $2::text::numeric(20,0) FOR UPDATE",
                        )
                        .bind(claim.game_session_id().as_bytes().as_slice())
                        .bind(claim.command_id().get().to_string())
                        .fetch_optional(&mut *tx)
                        .await?;
                        let Some(row) = row else {
                            return Ok(Err(CharacterProgressionError::InvalidInput));
                        };
                        if uuid_text(row.try_get("character_id")?)? != *character.as_bytes()
                            || row.try_get::<String, _>("transition_key")?
                                != request.transition_key
                        {
                            return Ok(Err(CharacterProgressionError::InvalidInput));
                        }
                        if row.try_get::<String, _>("state")? != "PENDING" {
                            return Ok(Ok(QuestTransitionOutcome::ObligationClosed));
                        }
                        if let Some(required) = required_mint {
                            // A group's bound flag is written only for this exact durable MINT.
                            // The existing Character root lock serializes all group observations.
                            let proven: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_reward_claim_mint_receipts WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric(20,0) AND character_id=encode($3,'hex')::uuid AND claim_family='RewardClaim' AND claim_production_key=$4)")
                                .bind(claim.game_session_id().as_bytes().as_slice())
                                .bind(claim.command_id().get().to_string())
                                .bind(character.as_bytes().as_slice()).bind(required)
                                .fetch_one(&mut *tx).await?;
                            if !proven { return Ok(Err(CharacterProgressionError::InvalidInput)); }
                        }

                    }

                    let quest = transition.quest.as_str();
                    let save_restart = catalogue.save_event_restart(quest);
                    let current_hash = catalogue
                        .definition_hash(quest)
                        .ok_or(DurabilityError::InvalidStoredState)?;
                    let stored_state = sqlx::query(
                        "SELECT pinned_content_revision, definition_hash, \
                                completed_character_revision IS NOT NULL AS completed \
                           FROM game_character_quest_states \
                          WHERE character_id = encode($1,'hex')::uuid AND quest_key = $2 \
                          FOR UPDATE",
                    )
                    .bind(id)
                    .bind(quest)
                    .fetch_optional(&mut *tx)
                    .await?;
                    let (pin, hash, refusal) = match &stored_state {
                        Some(row) => {
                            let hash: [u8; 32] = row
                                .try_get::<Vec<u8>, _>("definition_hash")?
                                .try_into()
                                .map_err(|_| DurabilityError::InvalidStoredState)?;
                            // §6: a completed quest keeps its pin and no longer blocks.
                            let blocked =
                                hash != current_hash && (save_restart.is_some() || (!row.try_get::<bool, _>("completed")? && oteryn_gameplay_quests::quest::npc_rules::legacy_defaults(&catalogue, quest, &hash).is_none()));
                            (
                                row.try_get::<String, _>("pinned_content_revision")?,
                                hash,
                                blocked.then_some(QuestRefusal::RevisionMismatch),
                            )
                        }
                        None => {
                            let full = !capacity::new_state_fits(&mut tx, character).await?;
                            (
                                content_revision.clone(),
                                current_hash,
                                full.then_some(QuestRefusal::CapacityExceeded),
                            )
                        }
                    };
                    if refusal.is_none() && let Some(restart) = save_restart
                        && (transition.completes || transition.effects.iter().any(|effect|
                            restart.effects.iter().any(|reset| reset.track == effect.track))) {
                        let Some(epoch) = &save_event_epoch else {
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        };
                        // Read current-save progress under the Character root
                        // lock; the current World and gameplay fence were resolved above.
                        let restarted: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_event_quest_progress p WHERE p.character_id=encode($1,'hex')::uuid AND p.world_id=encode($2,'hex')::uuid AND p.quest_key=$3 AND p.reset_epoch=$4::text::numeric AND p.transition_key=$5)")
                            .bind(id).bind(fence.runtime_scope.world_id().as_bytes().as_slice()).bind(quest).bind(epoch).bind(&restart.key).fetch_one(&mut *tx).await?;
                        let eligible = if request.transition_key == restart.key { !restarted } else { restarted };
                        if !eligible {
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                    }
                    let final_flags: Vec<String> = if request.transition_key == oteryn_gameplay_quests::quest::monk_shrines::FINISH {
                        oteryn_gameplay_quests::quest::monk_shrines::NAMES.iter().map(|name|
                            format!("{}{name}", oteryn_gameplay_quests::quest::monk_shrines::FLAG_PREFIX)).collect()
                    } else { Vec::new() };
                    let trial = super::competitive_trial::TrialAction::for_transition(&request.transition_key);
                    let trial_reset_tracks = trial.as_ref().map(|action| action.reset_tracks()).unwrap_or_default();
                    let mut keys: Vec<&str> = transition
                        .effects
                        .iter()
                        .map(|effect| effect.track.as_str())
                        .collect();
                    let annual_redemption = quest == oteryn_gameplay_quests::quest::bewitched::QUEST
                        && keys.iter().any(|key| key.starts_with(WRITER.redeemed));
                    if annual_redemption {
                        // Earlier saves stamped only the purchased colour. Lock every colour
                        // with the balance so those purchases count against the shared limit.
                        keys.extend(catalogue.declared_tracks()
                            .filter(|track| track.quest == quest && track.key.starts_with(WRITER.redeemed))
                            .map(|track| track.key.as_str()));
                    }
                    keys.extend(trial_reset_tracks.iter().map(String::as_str));
                    keys.extend(catalogue.completion_tracks(quest));
                    let tower_rank = oteryn_gameplay_quests::quest::world_callbacks::tower_nightmare_rank(&transition.key);
                    keys.extend(tower_rank);
                    use oteryn_gameplay_quests::quest::dreamer_death_ring;
                    let dreamer_ranks = if transition.key == dreamer_death_ring::JOURNEY_RESET {
                        dreamer_death_ring::ORDER_RANKS.as_slice()
                    } else {
                        &[]
                    };
                    keys.extend(dreamer_ranks.iter().copied());
                    if oteryn_gameplay_quests::quest::shared_world_progress::accepted_task(&request.transition_key).is_some() {
                        for key in oteryn_gameplay_quests::quest::shared_world_progress::hive_mission_tracks() {
                            keys.push(key);
                        }
                    }

                    let grizzly_keys = grizzly_action.as_ref().map(|_| {
                        oteryn_gameplay_quests::quest::grizzly_adams::storage_keys()
                    }).unwrap_or_default();
                    keys.extend(grizzly_keys.iter().map(String::as_str));
                    keys.extend(final_flags.iter().map(String::as_str));
                    if let Some(callback) = &reward_callback {
                        keys.extend(callback.prerequisite_tracks());
                        keys.extend(callback.participants.iter().flat_map(oteryn_gameplay_quests::quest::reward_callbacks::QuestParticipant::tracks));
                    }
                    if transition.key == oteryn_gameplay_quests::quest::threatened_dreams::NIGHTMARE_REPORT {
                        keys.extend(oteryn_gameplay_quests::quest::threatened_dreams::NIGHTMARE_KILL_COUNTS);
                    }
                    if quest == venore_predecessor::QUEST {
                        keys.extend([venore_predecessor::STAGE, venore_predecessor::LAST_REPORT]);
                    }
                    keys.sort_unstable(); keys.dedup();
                    let rows = sqlx::query(
                        "SELECT track_key, quest_key, value FROM game_character_quest_tracks \
                          WHERE character_id = encode($1,'hex')::uuid \
                            AND track_key = ANY($2::text[]) \
                          ORDER BY track_key FOR UPDATE",
                    )
                    .bind(id)
                    .bind(&keys)
                    .fetch_all(&mut *tx)
                    .await?;
                    let mut stored = BTreeMap::new();
                    for row in &rows {
                        let key: String = row.try_get("track_key")?;
                        let read_only = tower_rank == Some(key.as_str()) || dreamer_ranks.contains(&key.as_str()) || reward_callback.as_ref().is_some_and(|c|
                            c.prerequisite_tracks().any(|track| track == key) || c.participants.iter().any(|p| p.tracks().any(|track| track == key)));
                        let expected_owner: &str = if read_only {
                            &catalogue.track(&key).ok_or(DurabilityError::InvalidStoredState)?.quest
                        } else { quest };
                        if row.try_get::<String, _>("quest_key")? != expected_owner {
                            return Err(DurabilityError::InvalidStoredState);
                        }
                        stored.insert(key, row.try_get("value")?);
                    }
                    if refusal.is_none()
                        && transition.key == oteryn_gameplay_quests::quest::threatened_dreams::NIGHTMARE_REPORT
                        && !oteryn_gameplay_quests::quest::threatened_dreams::nightmare_report_ready(&stored)
                    {
                        tx.rollback().await?;
                        return Ok(Ok(super::stage_refusal::at_exit(&request)));
                    }
                    if dreamer_ranks.iter().any(|track| stored.get(*track).is_some_and(|rank| *rank > 0)) {
                        tx.rollback().await?;
                        return Ok(Ok(super::stage_refusal::at_exit(&request)));
                    }
                    if quest == WRITER.spike {
                        super::storage::restore_spike_visits(&mut tx, character, &mut stored).await?;
                    }
                    // Resolve World authority before planning lifecycle-driven
                    // Character resets. Receipt replay returned above this boundary.
                    let hive_progress = quest == oteryn_gameplay_quests::quest::shared_world_progress::HIVE_QUEST
                        && oteryn_gameplay_quests::quest::shared_world_progress::records_counter_progress(transition);
                    let shared_counter = if refusal.is_none() && (
                        oteryn_gameplay_quests::quest::shared_world_progress::binding(&request.transition_key).is_some()
                        || oteryn_gameplay_quests::quest::shared_world_progress::accepted_task(&request.transition_key).is_some()
                        || hive_progress) {
                        let world=fence.runtime_scope.world_id();
                        let epoch:String=sqlx::query_scalar("SELECT coalesce((SELECT reset_epoch FROM game_world_reset_active WHERE world_id=encode($1,'hex')::uuid),0)::text")
                            .bind(world.as_bytes().as_slice()).fetch_one(&mut *tx).await?;
                        let epoch=epoch.parse::<u64>().map_err(|_|DurabilityError::InvalidStoredState)?;
                        let Some(counter_authority)=super::super::world_event::changes::counters::authorize(
                            &mut tx,&recovery,&node,fence.runtime_scope,fence.scope_ownership_generation,epoch,
                        ).await? else {
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        };
                        Some((epoch,counter_authority))
                    } else { None };
                    // Every Hive objective and turn-in must belong to a cycle
                    // with a fresh acceptance. Old active flags are not that proof.
                    let first_hive_cycle = if hive_progress && shared_counter.is_some() {
                        match super::super::world_event::changes::counters::shared_progress::first_in_hive_cycle(
                            &mut tx,fence.runtime_scope,crate::foundation::CharacterId::decode(character.as_bytes()).map_err(|_|DurabilityError::InvalidStoredState)?,
                        ).await? {
                            Some(first) => Some(first),
                            None => return Ok(Ok(super::stage_refusal::at_exit(&request))),
                        }
                    } else { None };
                    let counter_reset_plan = if first_hive_cycle == Some(true) {
                        let Some(task) = oteryn_gameplay_quests::quest::shared_world_progress::accepted_task(&request.transition_key) else {
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        };
                        match oteryn_gameplay_quests::quest::shared_world_progress::plan_hive_cycle_acceptance(&catalogue,&stored,task) {
                            Ok(plan) => Some(plan),
                            Err(refusal) => return Ok(Ok(QuestTransitionOutcome::Refused(refusal))),
                        }
                    } else { None };
                    let refusal = if refusal.is_none() {
                        if collection.is_some() {
                            owed_row
                                .as_ref()
                                .is_none_or(|row| !row.definition_matches)
                                .then_some(QuestRefusal::StageMismatch)
                        } else { None }
                    } else { refusal };
                    let refusal = if refusal.is_none() {
                        if let Some(usage) = &terrain_usage {
                            (!super::terrain_use::admit(&mut tx, fence, &request, quest, usage).await?)
                                .then_some(QuestRefusal::StageMismatch)
                        } else { None }
                    } else { refusal };
                    let refusal = if refusal.is_none() {
                        if let Some(usage) = &board_usage {
                            (!super::task_board_use::admit(&mut tx, fence, &request, usage).await?)
                                .then_some(QuestRefusal::StageMismatch)
                        } else { None }
                    } else { refusal };
                    // Parent guards use the same root lock and sorted track locks as
                    // owned writes. A conversation snapshot cannot authorize value.
                    let refusal = refusal.or_else(|| {
                        reward_callback.as_ref().is_some_and(|c|
                            !c.meets_track_requirements(&catalogue, &stored))
                            .then_some(QuestRefusal::StageMismatch)
                    });
                    let refusal = refusal.or_else(|| {
                        (!final_flags.is_empty()
                            && oteryn_gameplay_quests::quest::monk_shrines::completed_count(&stored)
                                != final_flags.len() as i64)
                            .then_some(QuestRefusal::StageMismatch)
                    });
                    let refusal=if refusal.is_none() {
                        if let Some(death)=&native {(!death.admit(&mut tx,fence,&catalogue).await?).then_some(QuestRefusal::StageMismatch)} else {None}

                    } else {refusal};
                    let refusal = refusal.or_else(|| {
                        (native.is_some()
                            && oteryn_gameplay_quests::quest::source_deaths::rule(&transition.key)
                                .is_some_and(|rule| !rule.has_required_storage(&stored)))
                            .then_some(QuestRefusal::StageMismatch)
                    });
                    let mut grizzly_plan = None;
                    let refusal = if let (None, Some(action)) = (refusal, &grizzly_action) {
                        match grizzly::evaluate(&mut tx, character, &stored, &state, action,
                            *grizzly_gate, *grizzly_policy).await? {
                            Ok(plan) => { grizzly_plan = Some(plan); None }
                            Err(refusal) => Some(refusal),
                        }
                    } else { refusal };
                    let refusal = if refusal.is_none() {
                        if let Some(source) = grizzly_party.as_ref().or_else(||native.as_ref().and_then(|death|death.party())) {
                            let at_death = match &native {
                                Some(Death(super::native_kills::NativeQuestDeath { source: super::native_kills::NativeDeathSource::PositionedParty { hunt_at, .. }, .. }, _)) => *hunt_at,
                                _ => None,
                            };
                            match super::super::world_party::frozen_kill_membership(&mut tx, &fence, source, at_death).await {
                                Ok(true) => None,
                                Ok(false) => Some(QuestRefusal::StageMismatch),
                                Err(super::super::spell_item_transaction::SpellItemError::Durability(error)) => return Err(error),
                                Err(super::super::spell_item_transaction::SpellItemError::Database(error)) => return Err(error.into()),
                                Err(_) => Some(QuestRefusal::StageMismatch),
                            }
                        } else { None }
                    } else { refusal };
                    let refusal = if refusal.is_none() {
                        if let Some((permit, context)) = grizzly_boss.as_ref() {
                            (!grizzly_boss::admit(&mut tx, permit, fence, context).await?)
                                .then_some(QuestRefusal::StageMismatch)
                        } else { None }
                    } else { refusal };
                    // Reading all Grizzly inputs does not reserve capacity for untouched tracks.
                    let mut written_keys: Vec<&str> = if let Some(plan) = &counter_reset_plan {
                        plan.iter().map(|change|change.track.as_str()).collect()
                    } else if oteryn_gameplay_quests::quest::shared_world_progress::accepted_task(&request.transition_key).is_some() {
                        transition.effects.iter().map(|effect|effect.track.as_str()).collect()
                    } else { grizzly_plan.as_ref().map_or_else(
                        || keys.iter().copied().filter(|key| tower_rank != Some(*key) && !dreamer_ranks.contains(key) && reward_callback.as_ref().is_none_or(|c|
                            !c.prerequisite_tracks().any(|track| track == *key)))
                            .filter(|key| ![venore_predecessor::STAGE, venore_predecessor::LAST_REPORT].contains(key))
                            .filter(|key| transition.effects.iter().any(|effect| effect.track.as_str() == *key)
                                || !catalogue.completion_tracks(quest).any(|read| read == *key)).collect(),
                        |plan| plan.changes.iter().map(|change| change.track.as_str()).collect(),
                    ) };
                    // Claim markers for journeys added after their chests were already live.
                    let historical_claims: BTreeMap<_, _> = catalogue.historical_mint_tracks(quest)
                        .filter(|(track, _)| !stored.contains_key(*track) && !written_keys.contains(track))
                        .map(|(track, claim)| (claim, track)).collect();
                    let historical_tracks = if refusal.is_none() && !historical_claims.is_empty() {
                        let claim_keys: Vec<_> = historical_claims.keys().map(String::as_str).collect();
                        let claims: Vec<String> = sqlx::query_scalar(
                            "SELECT c.claim_production_key FROM game_reward_claims c
                             JOIN game_reward_claim_mint_receipts r ON r.transaction_id = c.claimed_transaction_id
                             WHERE c.character_id = encode($1,'hex')::uuid AND c.claim_family = 'RewardClaim'
                               AND c.claim_production_key = ANY($2::text[]) AND c.next_allowed_at IS NULL
                               AND r.character_id = c.character_id AND r.claim_family = c.claim_family
                               AND r.claim_production_key = c.claim_production_key
                               AND NOT EXISTS (SELECT 1 FROM game_character_quest_obligations o
                                   WHERE o.claim_game_session_id = r.game_session_id AND o.claim_command_id = r.command_id)",
                        ).bind(id).bind(claim_keys).fetch_all(&mut *tx).await?;
                        claims.iter().filter_map(|claim| historical_claims.get(claim).copied()).collect::<Vec<_>>()
                    } else { Vec::new() };
                    written_keys.extend(historical_tracks.iter().copied());
                    let new_tracks = written_keys.iter().filter(|key| !stored.contains_key(**key)).count();
                    let refusal = match refusal {
                        Some(refusal) => Some(refusal),
                        None if new_tracks > 0 => {
                            let existing = written_keys
                                .iter()
                                .filter(|key| stored.contains_key(**key))
                                .count();
                            (!capacity::tracks_fit(&mut tx, character, &written_keys, existing).await?)
                                .then_some(QuestRefusal::CapacityExceeded)
                        }
                        None => None,
                    };
                    // QUEST-GATE-0 §5.5: the already-held character_root lock serializes all
                    // inserts and consumption of this Character's XP obligations. Count them
                    // before any write; FOR UPDATE here would require the UPDATE privilege
                    // intentionally absent from the runtime role. At RL-10 refuse whole.
                    let reward_experience = grizzly_plan.as_ref()
                        .map_or(reward_experience, |plan| plan.experience);
                    let xp_full = match (refusal, reward_experience) {
                        (None, Some(_)) => {
                            let pending = sqlx::query(
                                "SELECT reward_occurrence_id::text \
                                   FROM game_character_quest_xp_obligations \
                                  WHERE character_id = encode($1,'hex')::uuid \
                                  ORDER BY game_character_quest_xp_obligations.reward_occurrence_id",
                            )
                            .bind(id)
                            .fetch_all(&mut *tx)
                            .await?;
                            pending.len() >= QUESTGATE0_RL_10
                        }
                        _ => false,
                    };
                    let now = quest_root.quest_transaction_seconds(&mut tx).await?;
                    if let Some(defaults) = oteryn_gameplay_quests::quest::npc_rules::legacy_defaults(&catalogue, quest, &hash) {
                        for key in &keys {
                            if let Some(value) = defaults.get(*key) {
                                stored.entry((*key).to_owned()).or_insert(*value);
                            }
                        }
                    }
                    if let Some(super::QuestSourceAction::SoulWar(input))=&source_action
                        && let super::soul_war_source::SoulWarSourceAction::Step(step)=input.as_ref() {
                        step.observe_spite_clock(stored.get(oteryn_gameplay_quests::quest::soul_war::source_items::SPITE_FIRE).copied().unwrap_or(0),now);
                    }
                    // Historical receipts returned above. Every native rule draws at most once
                    // from the locked state, and commits its outcome with the same receipt.
                    let sides = transition.effects.iter().find_map(|effect| match effect.effect {
                        oteryn_gameplay_quests::quest::QuestEffectKind::Native(rule) => Some(rule),
                        _ => None,
                    }).and_then(|rule| rule.roll_sides(&stored));
                    let roll = if let Some(sides) = sides {
                        Some(crate::durability::receipt_random::draw(
                            &mut tx, character, request.cause.key(), "quest-use-outcome", sides,
                        ).await?)
                    } else { None };
                    // A pre-flag Spike run was admitted against its persisted main counter.
                    // Materialize its start flag with this first credited kill and receipt.
                    let legacy_spike = native.as_ref().and_then(|event| {
                        let Death(death, _) = event else { return None; };
                        use oteryn_gameplay_quests::quest::native_kills;
                        native_kills::spike_task(&death.transition)?;
                        let counter = native_kills::counter(&death.transition)?;
                        (stored.get(counter.gate).copied().unwrap_or(0) == 0).then(|| {
                            let mut adapted = transition.clone();
                            let gate = &mut adapted.effects[0];
                            gate.from = oteryn_gameplay_quests::quest::QuestComparison::Eq(0);
                            gate.effect = oteryn_gameplay_quests::quest::QuestEffectKind::Set(1);
                            adapted
                        })
                    });
                    let transition = legacy_spike.as_ref().unwrap_or(transition);
                    let group_transition = match context.as_ref().and_then(|(_, context, _)| context.timira_group) {
                        Some((session, command)) if session != [0; 16] && command != 0 => {
                            let Some(transition) = callback.as_ref().and_then(|callback| {
                                oteryn_gameplay_quests::quest::world_callbacks::timira_group::shared_transition(callback, transition)
                            }) else {
                                return Ok(Err(CharacterProgressionError::InvalidInput));
                            };
                            Some(transition)
                        }
                        Some(_) => return Ok(Err(CharacterProgressionError::InvalidInput)),
                        None => None,
                    };
                    let transition = group_transition.as_ref().unwrap_or(transition);
                    // The principal settles first. Its immutable receipt fixes the value
                    // shared by this death, even if a peer settles on a later retry.
                    let shared_organisms = if let Some(Death(death, _)) = &native
                        && oteryn_gameplay_quests::quest::native_kills::organisms_task(&death.transition)
                        && let super::native_kills::NativeDeathSource::OrganismsPeer { party, uncredited_killer_value } = &death.source
                        && party.character != *character.as_bytes()
                    {
                        let counter = oteryn_gameplay_quests::quest::native_kills::counter(&death.transition)
                            .ok_or(DurabilityError::InvalidStoredState)?;
                        let (cause, ordinal) = request.cause.key();
                        let shared: Option<i64> = if let Some(value) = uncredited_killer_value {
                            Some(*value)
                        } else {
                            sqlx::query_scalar("SELECT values_after[array_position(track_keys,$4)] FROM game_character_quest_receipts
                            WHERE character_id=encode($1,'hex')::uuid AND cause_kind='creature_death' AND cause_id=encode($2,'hex')::uuid
                            AND cause_ordinal=$5::text::numeric AND transition_key=$3 AND $4=ANY(track_keys)")
                            .bind(party.character.as_slice()).bind(cause.as_slice()).bind(&death.transition)
                            .bind(counter.track).bind(ordinal.to_string()).fetch_optional(&mut *tx).await?
                        };
                        let Some(after) = shared else { return Ok(Ok(super::stage_refusal::at_exit(&request))); };
                        let mut adapted = transition.clone();
                        let effect = adapted.effects.iter_mut().find(|effect| effect.track == counter.track).ok_or(DurabilityError::InvalidStoredState)?;
                        effect.from = oteryn_gameplay_quests::quest::QuestComparison::Any;
                        effect.effect = oteryn_gameplay_quests::quest::QuestEffectKind::Set(after);
                        Some(adapted)
                    } else { None };
                    let transition = shared_organisms.as_ref().unwrap_or(transition);
                    // Keep the real personal before/after values for the collection receipt.
                    // The receipt trigger checks stock for the active reset epoch under its Channel key.
                    let shared_chest = callback.as_ref().is_some_and(|world|
                        world.key == WRITER.chest);
                    let mut collection;
                    let evaluation = if shared_chest {
                        collection = transition.clone();
                        let [stamp] = collection.effects.as_mut_slice() else {
                            return Err(DurabilityError::InvalidStoredState);
                        };
                        stamp.from = oteryn_gameplay_quests::quest::QuestComparison::Any;
                        &collection
                    } else {
                        transition
                    };
                    let prepare_reward = if refusal.is_none()
                        && let Some(Death(death, _)) = &native
                        && let Some(rule) = death.prepare_reward()
                        && let QuestCause::CreatureDeath(occurrence) = request.cause
                    { Some((rule, occurrence)) } else { None };
                    let mut changes = match refusal
                        .map_or_else(|| grizzly_plan.as_ref().map_or_else(
                            || counter_reset_plan.as_ref().map_or_else(
                                || catalogue.evaluate_with_roll(evaluation, &stored, now, roll),
                                |plan| Ok(plan.clone())),
                            |plan| Ok(plan.changes.clone())), Err)
                        .and_then(|changes| {
                            if xp_full {
                                Err(QuestRefusal::OutOfRange)
                            } else {
                                Ok(changes)
                            }
                        }) {
                        Ok(changes) => changes,
                        Err(refusal) => {
                            if let Some((rule, occurrence)) = prepare_reward
                                && refusal == QuestRefusal::StageMismatch
                                && stored.get(rule.received_track).zip(catalogue.track(rule.received_track))
                                    .is_some_and(|(value, track)| *value != track.initial)
                            {
                                super::source_deaths::grant_prepare_achievement(
                                    &mut tx, character, rule, occurrence.as_bytes(),
                                ).await?;
                                commit_semantic_transaction(tx, deadline).await?;
                                return Ok(Ok(QuestTransitionOutcome::Refused(refusal)));
                            }
                            if let Some(recipe) = timer_recipe
                                && refusal == QuestRefusal::StageMismatch
                                && stored.get(recipe.track).copied().unwrap_or(-1) > recipe.maximum_before {
                                server_timer::record(&mut tx,fence,&request,recipe,stored.get(recipe.track).copied().unwrap_or(-1),None).await?;
                                server_timer::audit(&mut tx,&request).await?;
                                commit_semantic_transaction(tx,deadline).await?;
                                return Ok(Ok(QuestTransitionOutcome::Refused(refusal)));
                            }
                            if grizzly_action.is_some() {
                                grizzly::record_refusal(&mut tx, character, &request, &binding, refusal).await?;
                                commit_semantic_transaction(tx, deadline).await?;
                                return Ok(Ok(QuestTransitionOutcome::Refused(refusal)));
                            }
                            if refusal == QuestRefusal::StageMismatch
                                && callback.as_ref().is_some_and(|callback| callback.trigger
                                    != oteryn_gameplay_quests::quest::world_callbacks::Trigger::StepIn)
                            {
                                super::stage_refusal::log(transition, &stored);
                            }
                            let Some(claim) = obligation else {
                                // Dropping the transaction rolls back: nothing is written.
                                if context.is_some() {
                                    tx.rollback().await?;
                                }
                                return Ok(Ok(QuestTransitionOutcome::Refused(refusal)));
                            };
                            let next = if refusal == QuestRefusal::RevisionMismatch {
                                "WAITING_MIGRATION"
                            } else {
                                "REFUSED"
                            };
                            let updated = sqlx::query(
                                "UPDATE game_character_quest_obligations \
                                    SET state = $3, result_code = $4, \
                                        updated_at = greatest(updated_at, \
                                          floor(extract(epoch FROM statement_timestamp())*1000)::bigint) \
                                  WHERE claim_game_session_id = encode($1,'hex')::uuid \
                                    AND claim_command_id = $2::text::numeric(20,0) \
                                    AND state = 'PENDING'",
                            )
                            .bind(claim.game_session_id().as_bytes().as_slice())
                            .bind(claim.command_id().get().to_string())
                            .bind(next)
                            .bind(refusal.code())
                            .execute(&mut *tx)
                            .await?;
                            if updated.rows_affected() != 1 {
                                return Err(DurabilityError::InvalidStoredState);
                            }
                            commit_semantic_transaction(tx, deadline).await?;
                            return Ok(Ok(QuestTransitionOutcome::Refused(refusal)));
                        }
                    };

                    if let Some(Death(death, _)) = &native
                        && (!death.charge_cooldown(&mut tx, fence).await?
                            || !death.apply_outfit(&mut tx, fence, &request, &catalogue).await?) {
                        return Ok(Ok(super::stage_refusal::at_exit(&request)));
                    }

                    if let Some(trial) = &trial
                        && !trial.apply(&mut tx, fence.runtime_scope.world_id(), id, now, &stored, &mut changes).await?
                    {
                        return Ok(Ok(super::stage_refusal::at_exit(&request)));
                    }
                    // A native death reads its mission gate; it must not move that mission epoch.
                    if native.is_some() {
                        changes.retain(|change| change.before != change.after || (shared_organisms.is_some()
                            && change.track == oteryn_gameplay_quests::quest::native_kills::ORGANISMS));
                    }
                    if request.transition_key == WRITER.brooch {
                        // The chest checks the active visit before handing out the brooch.
                        // Only room entry establishes the revision used by the kill fence.
                        changes.retain(|change| change.before != change.after
                            || change.track != WRITER.entered);
                    }
                    if oteryn_gameplay_quests::quest::make_believe::mimar_floor_portal(&request.transition_key) {
                        // The floor crossing updates its cooldown. Keep the story revision
                        // captured when the fight admitted the player.
                        changes.retain(|change| change.before != change.after
                            || change.track != oteryn_gameplay_quests::quest::make_believe::THALASSARA);
                    }
                    changes.extend(historical_tracks.into_iter().map(|track| QuestTrackChange {
                        track: track.to_owned(), before: 0, after: 1,
                    }));
                    // A once-claim minted before its completion set existed wrote no
                    // obligation, so its claim track can never be set. Its MINT receipt
                    // without an obligation still proves the claim (PK and unique probes).
                    // A completed quest never completes again through such a claim.
                    let completed = match &stored_state {
                        Some(row) => row.try_get::<bool, _>("completed")?,
                        None => false,
                    };
                    let candidates =
                        catalogue.unsatisfied_mint_claims(transition, &stored, &changes, completed);
                    let mut historical = Vec::new();
                    if !candidates.is_empty() {
                        let claims: Vec<&str> = candidates.iter().map(|(claim, _)| *claim).collect();
                        let minted: Vec<String> = sqlx::query_scalar(
                            "SELECT c.claim_production_key FROM game_reward_claims c \
                               JOIN game_reward_claim_mint_receipts r \
                                 ON r.transaction_id = c.claimed_transaction_id AND r.character_id = c.character_id \
                                AND r.claim_family = c.claim_family AND r.claim_production_key = c.claim_production_key \
                              WHERE c.character_id = encode($1,'hex')::uuid AND c.claim_family = 'RewardClaim' \
                                AND c.claim_production_key = ANY($2::text[]) \
                                AND NOT EXISTS (SELECT 1 FROM game_character_quest_obligations o \
                                   WHERE o.claim_game_session_id = r.game_session_id \
                                     AND o.claim_command_id = r.command_id)",
                        )
                        .bind(id)
                        .bind(&claims)
                        .fetch_all(&mut *tx)
                        .await?;
                        historical.extend(candidates.iter().filter(|(claim, _)| minted.iter().any(|key| key == claim)).map(|&(_, track)| track));
                    }
                    let completes = catalogue.completes_after_claim_sets_with(transition, &stored, &changes, &historical);
                    // Repeat deaths can still qualify while leaving every quest track unchanged.
                    if matches!(&native, Some(Death(..)))
                        && changes.is_empty() && !completes && reward_experience.is_none()
                    {
                        tx.rollback().await?;
                        return Ok(Ok(super::stage_refusal::at_exit(&request)));
                    }
                    if !super::rotten_blood_access::validate_access_changes(
                        &request.transition_key,&changes,state.try_get("level")?,
                    )? {
                        return Ok(Ok(super::stage_refusal::at_exit(&request)));
                    }
                    if callback.as_ref().is_some_and(|c| c.premium_required) {
                        let account: String = sqlx::query_scalar("SELECT account_id::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
                            .bind(character.as_bytes().as_slice()).fetch_one(&mut *tx).await?;
                        if !grizzly_gate.task_permitted(&mut tx, uuid_text(&account)?).await? {
                            tx.rollback().await?;
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                    }
                    // Historical receipts return above without requiring a new grant
                    // participant. Fresh effects still require the admitted generation.
                    if let Some(disguise) = callback.as_ref().and_then(|c| c.disguise.as_ref())
                        && context.as_ref().and_then(|(_, _, native)| *native).is_none_or(|native|
                            !native.policies().policies().iter().any(|policy|
                                policy.definition_key == disguise.creature
                                    && policy.definition_revision == "definition-r1"
                                    && policy.outfit_appearance().is_some()))
                    {
                        tx.rollback().await?;
                        return Ok(Ok(super::stage_refusal::at_exit(&request)));
                    }
                    // Historical receipts return above without requiring a new grant
                    // participant. Fresh effects still require the admitted generation.
                    if let Some(reward) = callback.as_ref().and_then(|c| c.effects.outfit_reward.as_ref())
                        && context.as_ref().and_then(|(_, _, native)| *native).is_none_or(|native|
                            !super::super::reward_claim_mint::quest::outfit_compatible(native, reward))
                    {
                        tx.rollback().await?;
                        return Ok(Ok(super::stage_refusal::at_exit(&request)));
                    }
                    if callback.as_ref().is_some_and(|world| world.key == oteryn_gameplay_quests::quest::make_believe::CULT_PORTAL) {
                        let valid = reward_admission.as_ref().is_some_and(|admission| {
                            admission.actor_conditions.is_some_and(|proof| proof.permits_recifar(fence, &request, admission.native.source_digest()))
                                && admission.weights.generation_digest() == admission.native.source_digest()
                        });
                        if !valid {
                            tx.rollback().await?;
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                    }
                    // Historical receipts already returned. A fresh journal change must
                    // carry the live condition owner's exact STEP/item-look proof.
                    if let Some(required) = callback.as_ref().and_then(|world| world.effects.requires_item_disguise.as_ref()) {
                        let valid = reward_admission.as_ref().is_some_and(|admission| {
                            admission.actor_conditions.is_some_and(|proof| proof.permits_world(fence, &request, admission.native.source_digest(), required))
                                && admission.weights.generation_digest() == admission.native.source_digest()
                        });
                        if !valid {
                            tx.rollback().await?;
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                    }
                    if let Some(super::QuestSourceAction::SoulWar(input))=&source_action
                        && let super::soul_war_source::SoulWarSourceAction::Step(step)=input.as_ref() {
                        let Some((permit, context, _))=&context else {return Err(DurabilityError::InvalidStoredState);};
                        if !super::super::quest_world_callback::consume_soul_war_source_step(
                            &mut tx,permit,fence,&request,step,now,context,(&recovery,&node),
                        ).await? {
                            tx.rollback().await?;
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                    }
                    if let Some(transform) = callback.as_ref().and_then(|c| c.effects.carried_target_transform.as_ref())
                        && !context.as_ref().and_then(|(_, _, native)| *native).is_some_and(|native|
                            super::super::quest_world_callback::carried_replacement_is_admitted(native, &transform.from, &transform.to))
                    {
                        tx.rollback().await?;
                        return Ok(Ok(super::stage_refusal::at_exit(&request)));
                    }
                    // The receipt lock above precedes the draw. The selected-item
                    // consumption proof records its ticket even when no item is won.
                    let reward_draw = callback.as_ref().and_then(|world| world.effects.reward_draw.as_ref());
                    let reward_roll = if let Some(draw) = reward_draw {
                        let Some(admission) = *reward_admission else { return Err(DurabilityError::InvalidStoredState); };
                        let revision = format!("sha256:{}", admission.native.source_digest().iter()
                            .map(|byte| format!("{byte:02x}")).collect::<String>());
                        if context.as_ref().is_none_or(|(_, world, _)| world.content_revision != revision)
                            || admission.weights.generation_digest() != admission.native.source_digest()
                        {
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                        let ticket: i32 = sqlx::query_scalar("SELECT floor(random() * $1::integer)::integer")
                            .bind(i32::try_from(draw.total_weight()).map_err(|_| DurabilityError::InvalidStoredState)?)
                            .fetch_one(&mut *tx).await?;
                        Some(ticket)
                    } else { None };
                    let drawn = match (reward_draw, reward_roll) {
                        (Some(draw), Some(ticket)) => Some(draw.outcome(ticket).ok_or(DurabilityError::InvalidStoredState)?),
                        _ => None,
                    };
                    if let Some(callback) = &callback {
                        use oteryn_gameplay_quests::quest::bewitched;
                        #[cfg(any(test, feature = "test-support"))]
                        let event_clock = quest_root.quest_test_clock_handle().and_then(|clock| {
                            let value = clock.load(std::sync::atomic::Ordering::Acquire);
                            (value >= 0).then_some(value)
                        });
                        #[cfg(not(any(test, feature = "test-support")))]
                        let event_clock = None;
                        if callback.key == bewitched::LEGACY_DAILY
                            || (bewitched::contribution(&callback.key)
                                && !super::super::world_event::rounds::contribute(
                                    &mut tx, fence.runtime_scope.world_id(), callback, event_clock,
                                ).await?)
                        {
                            tx.rollback().await?;
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                    }
                    if let (Some(callback), Some((permit, context, native))) = (&callback, &context)
                        && !super::super::quest_world_callback::consume(&mut tx, permit, fence, &request, callback, &mut changes, context, *native, now, (&recovery, &node), reward_roll).await?
                    {
                        tx.rollback().await?;
                        return Ok(Ok(super::stage_refusal::at_exit(&request)));
                    }
                    use oteryn_gameplay_quests::quest::lightbearer;
                    let timed_occurrence = if let Some(callback) = &callback
                        && let Some(action) = lightbearer::action(&callback.key) {
                        if !lightbearer::callbacks().map_err(|_| DurabilityError::InvalidStoredState)?
                            .contains(callback) {
                            tx.rollback().await?;
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                        let Some(start) = super::super::world_event::timed_objects::admit_lightbearer(
                            &mut tx, fence.runtime_scope.world_id(), fence.character_id, action,
                        ).await? else {
                            tx.rollback().await?;
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        };
                        Some((action, start))
                    } else { None };
                    if let Some(selection) = context.as_ref().and_then(|(_, context, _)| context.phosphorus.as_ref())
                        && !super::super::quest_world_callback::phosphorus_world::admit(
                            &mut tx, fence, request.cause, callback.as_ref().map_or("", |world| world.key.as_str()), selection,
                        ).await?
                    {
                        tx.rollback().await?;
                        return Ok(Ok(super::stage_refusal::at_exit(&request)));
                    }
                    let mut hoard_reward = None;
                    if native_claim {
                        let Some((permit, world, _)) = &context else { return Err(DurabilityError::InvalidStoredState); };
                        if !super::super::quest_world_callback::context_is_current(&mut tx, permit, fence, world).await? {
                            tx.rollback().await?;
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                    }
                    use super::super::world_event::changes::counters::{self, breach};
                    if let Some((binding, action)) = breach::Binding::for_callback(&request.transition_key) {
                        let Some((_, world, _)) = &context else {
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        };
                        let Some(authority) = counters::authorize(&mut tx, &recovery, &node,
                            fence.runtime_scope, fence.scope_ownership_generation, world.reset_epoch).await?
                        else {
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        };
                        let participant = crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                            .map_err(|_| DurabilityError::InvalidStoredState)?;
                        if !binding.settle(&mut tx, &authority, participant, action, request.cause).await? {
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                    }
                    if annual_redemption
                        && let Some(previous) = stored.iter().filter(|(key, _)| key.starts_with(WRITER.redeemed))
                            .map(|(_, value)| *value).max()
                        && !super::super::world_event::rounds::first_redemption_this_year(
                            &mut tx, now, previous,
                        ).await?
                    {
                        tx.rollback().await?;
                        return Ok(Ok(super::stage_refusal::at_exit(&request)));
                    }
                    if let (Some(callback), Some(admission), Some(tuple)) = (&reward_callback, *reward_admission, reward_tuple)
                        && let Err(mut reason) = super::super::reward_claim_mint::quest::apply(
                            &mut tx, tuple, (&reward_root, &recovery), &node, fence, &request,
                            callback, inactive_outcome, admission, reward_achievement.as_ref(), &catalogue, now, stored_state.is_none(),
                        ).await?
                    {
                        // Gnomally reports a missing payment before a destination problem.
                        // The attempted mint has not consumed any of the customer's tokens.
                        if matches!(reason, QuestRefusal::RewardInventoryFull | QuestRefusal::RewardTooHeavy) {
                            let payment: Vec<_> = callback.take.iter().map(|item| {
                                oteryn_gameplay_quests::quest::reward_callbacks::CarriedItemRequirement {
                                    item: item.item.clone(), count: item.count, map_source: None,
                                }
                            }).collect();
                            if !super::owned_items::holds(&mut tx, fence, &payment).await? {
                                reason = QuestRefusal::StageMismatch;
                            }
                        }
                        tx.rollback().await?;
                        return Ok(Ok(QuestTransitionOutcome::Refused(reason)));
                    }
                    if !super::super::world_event::changes::contributions::credit_quest(
                        &mut tx, &recovery, fence, request.cause, reward_callback.as_ref(),
                        callback.as_ref().zip(context.as_ref().map(|(_, context, _)| context.reset_epoch)),
                    ).await? {
                        tx.rollback().await?;
                        return Ok(Ok(super::stage_refusal::at_exit(&request)));
                    }
                    // Draw after the locked stage and authority checks. The same receipt
                    // records a miss, so replay never gets another roll for this cause.
                    let chance_missed = if let Some(chance) = callback.as_ref().and_then(|c| c.effects.reward_chance.as_ref()) {
                        let draw: i32 = sqlx::query_scalar("SELECT (1 + floor(random() * $1::integer))::integer")
                            .bind(i32::from(chance.denominator))
                            .fetch_one(&mut *tx).await?;
                        !chance.wins(draw)
                    } else {
                        false
                    };
                    if chance_missed {
                        for change in &mut changes {
                            change.after = change.before;
                        }
                        // A receipt names only tracks it writes. A miss keeps the stored
                        // tracks at their values and creates no row for the others.
                        if changes.iter().any(|change| stored.contains_key(&change.track)) {
                            changes.retain(|change| stored.contains_key(&change.track));
                        }
                    }
                    if !chance_missed
                        && let Some(world) = &callback
                        && world.item_reward.is_none()
                        // The belt slot needs the source row that only `give_world` writes.
                        && !world.effects.belt_fallback
                        && (world.state_operations.is_empty() || world.effects.item_reward_cooldown.is_some())
                        && !world.storage.iter().any(|storage| storage.add.is_some())
                        && world.world_reward_due(&changes)
                        && let Some(reward) = world.effects.item_reward.as_ref().or_else(|| drawn.and_then(|entry| entry.reward.as_ref()))
                    {
                        let (Some(admission), Some(tuple)) = (*reward_admission, reward_tuple) else { return Err(DurabilityError::InvalidStoredState); };
                        let (QuestCause::Use(command) | QuestCause::Step(command)) = request.cause else { return Err(DurabilityError::InvalidStoredState); };
                        if let Some((_, source, _)) = context.as_ref()
                            && !super::super::world_event::vintage::can_collect(&mut tx, fence, source.reset_epoch, &world.quest, &reward.item).await? {
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                        // Fresh value must use the generation proved by the physical
                        // occurrence. Historical receipts returned before this check.
                        let revision = format!("sha256:{}", admission.native.source_digest().iter()
                            .map(|byte| format!("{byte:02x}")).collect::<String>());
                        let claim = if let Some((action, start)) = timed_occurrence
                            && matches!(action, oteryn_gameplay_quests::quest::lightbearer::Action::Torch
                                | oteryn_gameplay_quests::quest::lightbearer::Action::Reward { .. }) {
                            super::super::reward_claim_mint::quest::QuestMintClaim::Cycle {
                                track: oteryn_gameplay_quests::quest::lightbearer::EVENT, value: start,
                            }
                        } else if shared_chest || world.has_fenced_regrowth_reward() {
                            super::super::reward_claim_mint::quest::QuestMintClaim::SourceUse
                        } else if let Some(track) = world.effects.item_reward_cycle.as_deref() {
                            let initial = catalogue.track(track).ok_or(DurabilityError::InvalidStoredState)?.initial;
                            super::super::reward_claim_mint::quest::QuestMintClaim::Cycle {
                                track, value: if world.clock_reward_epoch(track) || world.craft_reward_epoch(track) {
                                    changes.iter().find(|change| change.track == track)
                                        .ok_or(DurabilityError::InvalidStoredState)?.after
                                } else { stored.get(track).copied().unwrap_or(initial) },
                            }
                        } else if world.effects.item_reward_per_use || drawn.is_some() {
                            super::super::reward_claim_mint::quest::QuestMintClaim::WorldUse
                        } else { super::super::reward_claim_mint::quest::QuestMintClaim::Once };
                        let alternatives = &world.effects.alternative_rewards;
                        let selected_timira = if oteryn_gameplay_quests::quest::world_callbacks::timira_chest::room(world).is_some() {
                            use oteryn_gameplay_quests::quest::world_callbacks::timira_chest;
                            let draw: i32 = sqlx::query_scalar("SELECT floor(random() * $1::integer)::integer")
                                .bind(timira_chest::VISIBLE_CHANCE_BOUND).fetch_one(&mut *tx).await?;
                            let pool = timira_chest::pool(draw).ok_or(DurabilityError::InvalidStoredState)?;
                            let length = i32::try_from(pool.len()).map_err(|_| DurabilityError::InvalidStoredState)?;
                            let index: i32 = sqlx::query_scalar("SELECT floor(random() * $1::integer)::integer")
                                .bind(length).fetch_one(&mut *tx).await?;
                            let i = usize::try_from(index).map_err(|_| DurabilityError::InvalidStoredState)?;
                            let id = pool.get(i).ok_or(DurabilityError::InvalidStoredState)?;
                            Some(oteryn_gameplay_quests::quest::reward_callbacks::ItemReward {
                                item: format!("oteryn:item.tibia.i{id}"),
                                ..reward.clone()
                            })
                        } else { None };
                        let reward = if let Some(selected) = &selected_timira {
                            selected
                        } else if alternatives.is_empty() {
                            reward
                        } else {
                            let outcomes = i32::try_from(alternatives.len() + 1).map_err(|_| DurabilityError::InvalidStoredState)?;
                            let index: i32 = sqlx::query_scalar("SELECT floor(random() * $1::integer)::integer")
                                .bind(outcomes).fetch_one(&mut *tx).await?;
                            std::iter::once(reward).chain(alternatives).nth(usize::try_from(index).map_err(|_| DurabilityError::InvalidStoredState)?)
                                .ok_or(DurabilityError::InvalidStoredState)?
                        };
                        if world.key == WRITER.hoard {
                            hoard_reward = Some(reward.item.clone());
                        }
                        if context.as_ref().is_none_or(|(_, world, _)| world.content_revision != revision)
                            || admission.weights.generation_digest() != admission.native.source_digest()
                        { tx.rollback().await?; return Ok(Ok(super::stage_refusal::at_exit(&request))); }
                        let minted = if shared_chest {
                            super::super::reward_claim_mint::quest::captain_stock::collect(
                                &mut tx,tuple,&node,fence,command,&world.key,reward,admission
                            ).await?
                        } else {
                            match super::super::reward_claim_mint::quest::mint_decision(&mut tx,tuple,&node,fence,command,&world.key,claim,reward,admission,legacy_world_claim).await? {
                                Ok(_) => true,
                                Err(reason) => {
                                    tx.rollback().await?;
                                    return Ok(Ok(QuestTransitionOutcome::Refused(reason)));
                                }
                            }
                        };
                        if !minted {
                            tx.rollback().await?;
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                    }
                    if let Some(Death(death, content)) = &native
                        && let Some(reward) = oteryn_gameplay_quests::quest::source_deaths::rule(&death.transition)
                            .and_then(|rule| rule.outfit_reward.as_ref())
                    {
                        let Some(content) = content.filter(|content|
                            super::super::reward_claim_mint::quest::outfit_compatible(content, reward))
                        else {
                            tx.rollback().await?;
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        };
                        let QuestCause::CreatureDeath(occurrence) = request.cause else {
                            return Err(DurabilityError::InvalidStoredState);
                        };
                        super::super::character_appearance::grant_content_outfit(
                            &mut tx, fence.character_id, occurrence.as_bytes(), reward, content,
                        ).await?;
                    }
                    let mut mount_held = false;
                    if let Some(Death(death, content)) = &native
                        && let Some(mount) = oteryn_gameplay_quests::quest::source_deaths::rule(&death.transition)
                            .and_then(|rule| rule.mount_reward.as_ref())
                    {
                        let Some(content) = content.filter(|content|
                            super::super::quest_mount_rewards::mount_compatible(content, mount))
                        else {
                            tx.rollback().await?;
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        };
                        mount_held = super::super::quest_mount_rewards::grant_mount(
                            &mut tx, fence, &request, &death.transition, mount, content,
                        ).await?.is_none();
                    }
                    if let Some((rule, occurrence)) = prepare_reward {
                        super::super::character_appearance::quest_grants::grant_quest_outfit_mapping(
                            &mut tx, character, occurrence.as_bytes(), rule.outfit_grant, rule.outfit_provenance,
                        ).await?;
                        super::source_deaths::grant_prepare_achievement(
                            &mut tx, character, rule, occurrence.as_bytes(),
                        ).await?;
                    }
                    if matches!(&native, Some(Death(death, _))
                        if oteryn_gameplay_quests::quest::source_deaths::is_arbaziloth_first_clear(&death.transition))
                    {
                        use super::super::character_appearance::{QuestOutfitGrant, grant_quest_outfit};
                        let QuestCause::CreatureDeath(occurrence) = request.cause else {
                            return Err(DurabilityError::InvalidStoredState);
                        };
                        grant_quest_outfit(
                            &mut tx, fence.character_id, occurrence.as_bytes(), QuestOutfitGrant::FiendSlayer,
                        ).await?;
                    }
                    if let Some(Death(death, _)) = &native
                        && let super::native_kills::NativeDeathSource::EncounterRoom { death: occurrence, .. } = &death.source
                        && let Some(rule) = oteryn_gameplay_quests::quest::source_deaths::rule(&death.transition)
                    {
                        let event = occurrence.native_bytes();
                        if let Some(grant) = &rule.base_outfit {
                            use super::super::character_appearance::{QuestOutfitGrant, grant_quest_outfit};
                            grant_quest_outfit(
                                &mut tx, fence.character_id, &event, QuestOutfitGrant::EncounterBase(grant),
                            ).await?;
                        }
                        if let Some(achievement) = &rule.achievement {
                            let event = sha2::Sha256::new()
                                .chain_update(&event)
                                .chain_update(fence.character_id.as_bytes())
                                .finalize();
                            super::super::account_achievement::grant_missing(
                                &mut tx, fence.character_id, &[achievement], "oteryn:quest-encounter-death", &event,
                            ).await?;
                        }
                    }
                    if let Some(world) = &callback
                        && let Some(reward) = &world.effects.outfit_reward
                    {
                        let (cause, ordinal) = request.cause.key();
                        let occurrence = serde_json::to_vec(&(cause, ordinal, &world.key))
                            .map_err(|_| DurabilityError::InvalidStoredState)?;
                        super::super::character_appearance::grant_content_outfit(
                            &mut tx, fence.character_id, &occurrence, reward,
                            context.as_ref().and_then(|(_, _, native)| *native).ok_or(DurabilityError::InvalidStoredState)?).await?;
                    }
                    if let Some(world) = &callback
                        && world.effects.item_reward_cooldown.is_none()
                        && (world.item_reward.is_some() || world.effects.belt_fallback || !world.state_operations.is_empty()
                            || world.storage.iter().any(|storage| storage.add.is_some()))
                        && world.item_reward().is_some() {
                        let Some(admission) = *reward_admission else {
                            tx.rollback().await?;
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        };
                        let Some(tuple) = reward_tuple else { return Err(DurabilityError::InvalidStoredState); };
                        let revision = format!("sha256:{}", admission.native.source_digest().iter().map(|byte| format!("{byte:02x}")).collect::<String>());
                        if context.as_ref().is_none_or(|(_, world, _)| world.content_revision != revision)
                            || admission.weights.generation_digest() != admission.native.source_digest() {
                            tx.rollback().await?;
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                        if !super::super::reward_claim_mint::quest::give_world(&mut tx, tuple, &node, fence,
                            &request, world, admission).await? {
                            tx.rollback().await?;
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                    }
                    if let Some((permit, handover)) = world_handover.as_ref() {
                        use super::super::world_event::Handover;
                        let accepted = match handover {
                            Handover::Benevola(input) => super::super::world_event::changes::counters::benevola::consume(
                                &mut tx, permit, &recovery, &node, fence, &request, input).await?,
                            Handover::Vintage(input) => super::super::world_event::vintage::apply(
                                &mut tx, permit, fence, &request, input).await?,
                        };
                        if !accepted {
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                    }
                    if request.transition_key==oteryn_gameplay_quests::quest::hive_access::BUY {
                        let world=fence.runtime_scope.world_id();
                        let epoch:Option<String>=sqlx::query_scalar("SELECT reset_epoch::text FROM game_world_reset_active WHERE world_id=encode($1,'hex')::uuid")
                            .bind(world.as_bytes().as_slice()).fetch_optional(&mut *tx).await?;
                        let day=if let Some(epoch)=epoch {
                            super::super::world_event::changes::load(&mut tx,world,epoch.parse().map_err(|_|DurabilityError::InvalidStoredState)?).await?
                        }else{None};
                        if day.is_none_or(|day| !oteryn_gameplay_world_change::owner::is_active(&day,"hive_born")
                            || day.counter_stages[oteryn_gameplay_world_change::counter::CounterKind::HiveBorn.index()]<2) {
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                    }
                    if let Some((epoch,counter_authority)) = &shared_counter
                        && (oteryn_gameplay_quests::quest::shared_world_progress::binding(&request.transition_key).is_some()
                            || oteryn_gameplay_quests::quest::shared_world_progress::accepted_task(&request.transition_key).is_some()) {

                        let credited=super::super::world_event::changes::counters::shared_progress::credit_completed(
                            &mut tx,counter_authority,fence.runtime_scope,crate::foundation::CharacterId::decode(character.as_bytes()).map_err(|_|DurabilityError::InvalidStoredState)?,*epoch,
                            &request.transition_key,request.cause,&changes,
                        ).await?;
                        if !matches!(credited,super::super::world_event::changes::counters::CreditOutcome::Applied {..}) {
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                    }
                    if let Some(election) = oteryn_gameplay_world_change::owner::civic::rathleton()
                        && let Some(ballot) = election.ballot(&request.transition_key)
                        && !super::super::world_event::changes::civic::credit(
                            &mut tx, fence, request.cause, election, ballot,
                        ).await?
                    {
                        return Ok(Ok(super::stage_refusal::at_exit(&request)));
                    }
                    if let Some((change, lane)) = oteryn_gameplay_quests::quest::world_callbacks::cooperative_contribution(&request.transition_key) {
                        let (Some((_, context, _)), QuestCause::Use(command)) = (&context, request.cause) else {
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        };
                        let epoch = context.reset_epoch;
                        let Some(counter_authority) = super::super::world_event::changes::counters::authorize(
                            &mut tx, &recovery, &node, fence.runtime_scope, fence.scope_ownership_generation, epoch,
                        ).await? else {
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        };
                        let credited = super::super::world_event::changes::counters::shared_progress::credit_cooperative_use(
                            &mut tx, &counter_authority,
                            crate::foundation::CharacterId::decode(character.as_bytes()).map_err(|_| DurabilityError::InvalidStoredState)?,
                            command, change, lane,
                        ).await?;
                        if !matches!(credited, super::super::world_event::changes::counters::CreditOutcome::Applied {..}) {
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                    }
                    if oteryn_gameplay_quests::quest::fire_feathered_native::is_completion(&request.transition_key) {
                        let world=fence.runtime_scope.world_id();
                        let epoch:String=sqlx::query_scalar("SELECT coalesce((SELECT reset_epoch FROM game_world_reset_active WHERE world_id=encode($1,'hex')::uuid),0)::text")
                            .bind(world.as_bytes().as_slice()).fetch_one(&mut *tx).await?;
                        let epoch=epoch.parse::<u64>().map_err(|_|DurabilityError::InvalidStoredState)?;
                        let Some(counter_authority)=super::super::world_event::changes::counters::authorize(
                            &mut tx,&recovery,&node,fence.runtime_scope,fence.scope_ownership_generation,epoch,
                        ).await? else {return Ok(Ok(super::stage_refusal::at_exit(&request)))};
                        let credited=super::super::world_event::changes::counters::fire_feathered::credit_completed(
                            &mut tx,&counter_authority,fence.runtime_scope,crate::foundation::CharacterId::decode(character.as_bytes()).map_err(|_|DurabilityError::InvalidStoredState)?,epoch,request.cause,&changes,
                        ).await?;
                        if !matches!(credited,super::super::world_event::changes::counters::CreditOutcome::Applied{..}) {
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                    }
                    if !mount_held
                        && let Some(super::native_events::NativeQuestEvent::Death(death, _)) = &native
                        && let Some(achievement) = oteryn_gameplay_quests::quest::source_deaths::rule(&death.transition)
                            .and_then(|rule| rule.achievement.as_deref())
                    {
                        let QuestCause::CreatureDeath(occurrence) = request.cause else {
                            return Err(DurabilityError::InvalidStoredState);
                        };
                        super::super::account_achievement::grant_missing(
                            &mut tx, fence.character_id, &[achievement], "oteryn:quest-encounter-death", occurrence.as_bytes(),
                        ).await?;
                    }
                    if let Some(world) = &callback
                        && (!world.achievements.is_empty() || oteryn_gameplay_quests::quest::bewitched::contribution(&world.key))
                        && world.effects.achievement_at.as_ref().is_none_or(|guard| changes.iter().any(|change|
                            change.track == guard.track && change.after == guard.minimum && change.before < change.after)) {
                        let (cause, ordinal) = request.cause.key();
                        let occurrence = serde_json::to_vec(&(cause, ordinal, &world.key)).map_err(|_| DurabilityError::InvalidStoredState)?;
                        let occurrence = sha2::Sha256::digest(&occurrence);
                        let mut keys: Vec<_> = world.achievements.iter().map(String::as_str).collect();
                        if oteryn_gameplay_quests::quest::bewitched::contribution(&world.key) {
                            keys.extend(oteryn_gameplay_quests::quest::bewitched::milestones(&changes));
                        }
                        super::super::account_achievement::grant_missing(&mut tx, fence.character_id, &keys, "oteryn:quest-world-reward", &occurrence).await?;
                    }
                    let completes = completes && !chance_missed;
                    if completes {
                        use oteryn_gameplay_quests::quest::shared_world_progress as shared;
                        use oteryn_gameplay_world_change::counter::CounterKind as K;
                        let counter = match quest {
                            shared::HIVE_QUEST => Some(K::HiveBorn),
                            shared::DEEPLING_QUEST => Some(K::Deeplings),
                            _ => None,
                        };
                        if let Some(counter) = counter {
                            // Canonical completion is permanent history. A fresh
                            // completion must bind the declared source owner and
                            // independently resolve its current cycle under lock.
                            if transition.world_change.as_deref() != Some(counter.key()) {
                                tx.rollback().await?;
                                return Ok(Ok(super::stage_refusal::at_exit(&request)));
                            }
                            let current: Option<String> = sqlx::query_scalar("SELECT c.change_key FROM game_world_reset_active a JOIN game_world_change_counters c ON c.world_id=a.world_id AND c.reset_epoch=a.reset_epoch WHERE a.world_id=encode($1,'hex')::uuid AND c.change_key=$2 FOR SHARE OF a,c")
                                .bind(fence.runtime_scope.world_id().as_bytes().as_slice()).bind(counter.key()).fetch_optional(&mut *tx).await?;
                            if current.is_none() {
                                tx.rollback().await?;
                                return Ok(Ok(super::stage_refusal::at_exit(&request)));
                            }
                            // The Character root serializes completions; the World
                            // and counter locks keep this scope through projection.
                            let completed: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_current_counter_quest_progress p WHERE p.character_id=encode($1,'hex')::uuid AND p.world_id=encode($2,'hex')::uuid AND p.quest_key=$3 AND p.change_key=$4 AND p.completes)")
                                .bind(id).bind(fence.runtime_scope.world_id().as_bytes().as_slice()).bind(quest).bind(counter.key()).fetch_one(&mut *tx).await?;
                            if completed {
                                tx.rollback().await?;
                                return Ok(Ok(super::stage_refusal::at_exit(&request)));
                            }
                        }
                    }
                    if completes && let Some(epoch) = &save_event_epoch {
                        // The root lock serializes all event completions for this
                        // Character. Canonical completion from older saves neither
                        // proves nor blocks completion in the captured occurrence.
                        let completed: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_event_quest_progress p WHERE p.character_id=encode($1,'hex')::uuid AND p.world_id=encode($2,'hex')::uuid AND p.quest_key=$3 AND p.reset_epoch=$4::text::numeric AND p.completes)")
                            .bind(id).bind(fence.runtime_scope.world_id().as_bytes().as_slice()).bind(quest).bind(epoch).fetch_one(&mut *tx).await?;
                        if completed {
                            tx.rollback().await?;
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                    }
                    let committed_revision = root
                        .revision
                        .checked_add(1)
                        .ok_or(DurabilityError::InvalidStoredState)?;
                    if let Some(recipe) = timer_recipe {
                        server_timer::record(&mut tx,fence,&request,recipe,changes.first().ok_or(DurabilityError::InvalidStoredState)?.before,Some(committed_revision)).await?;
                    }
                    let (original, committed) =
                        (root.revision.to_string(), committed_revision.to_string());
                    for successor in [
                        "UPDATE game_character_roots \
                            SET character_revision = $2::text::numeric(20,0) \
                          WHERE character_id = encode($1,'hex')::uuid \
                            AND character_revision = $3::text::numeric(20,0)",
                        "UPDATE game_character_progression_state \
                            SET character_revision = $2::text::numeric(20,0) \
                          WHERE character_id = encode($1,'hex')::uuid \
                            AND character_revision = $3::text::numeric(20,0)",
                    ] {
                        let updated = sqlx::query(successor)
                            .bind(id)
                            .bind(&committed)
                            .bind(&original)
                            .execute(&mut *tx)
                            .await?;
                        if updated.rows_affected() != 1 {
                            return Err(DurabilityError::InvalidStoredState);
                        }
                    }

                    let (cause_id, ordinal) = request.cause.key();
                    let track_keys: Vec<&str> =
                        changes.iter().map(|change| change.track.as_str()).collect();
                    let before: Vec<i64> = changes.iter().map(|change| change.before).collect();
                    let after: Vec<i64> = changes.iter().map(|change| change.after).collect();
                    let receipt = sqlx::query(
                        "INSERT INTO game_character_quest_receipts(\
                           character_id, cause_kind, cause_id, cause_ordinal, transition_key, \
                           quest_key, request_binding, pinned_content_revision, definition_hash, \
                           completes, track_keys, values_before, values_after, \
                           original_character_revision, committed_character_revision, \
                           level_before, level_after, experience_before, experience_after, \
                           profile_revision, ruleset_revision, content_revision, \
                           simulation_revision, evidence_revision, declaration_revision, \
                           policy_revision, reward_revision, committed_at) \
                         SELECT s.character_id, $2, encode($3,'hex')::uuid, \
                           $4::text::numeric(20,0), $5, $6, $7, $8, $9, $10, $11::text[], \
                           $12::bigint[], $13::bigint[], $14::text::numeric(20,0), \
                           $15::text::numeric(20,0), s.level, s.level, s.total_experience, \
                           s.total_experience, s.profile_revision, s.ruleset_revision, \
                           s.content_revision, s.simulation_revision, s.evidence_revision, \
                           s.declaration_revision, s.policy_revision, s.reward_revision, \
                           floor(extract(epoch FROM statement_timestamp())*1000)::bigint \
                           FROM game_character_progression_state s \
                          WHERE s.character_id = encode($1,'hex')::uuid",
                    )
                    .bind(id)
                    .bind(request.cause.kind())
                    .bind(cause_id.as_slice())
                    .bind(ordinal.to_string())
                    .bind(&request.transition_key)
                    .bind(quest)
                    .bind(binding.as_slice())
                    .bind(&pin)
                    .bind(hash.as_slice())
                    .bind(completes)
                    .bind(&track_keys)
                    .bind(&before)
                    .bind(&after)
                    .bind(&original)
                    .bind(&committed)
                    .execute(&mut *tx)
                    .await;
                    if let Err(sqlx::Error::Database(error)) = &receipt
                        && error.constraint() == Some("game_captain_iglue_stock_available")
                    {
                        tx.rollback().await?;
                        return Ok(Ok(super::stage_refusal::at_exit(&request)));
                    }
                    if receipt?.rows_affected() != 1 {
                        return Err(DurabilityError::InvalidStoredState);
                    }
                    if !super::rotten_charges::project(
                        &mut tx, id, &committed, &request.transition_key, source_action.as_ref(),
                    ).await? {
                        tx.rollback().await?;
                        return Ok(Ok(super::stage_refusal::at_exit(&request)));
                    }
                    if let Some(world) = callback.as_ref().filter(|world| world.effects.floor_reward.is_some()) {
                        let Some((permit, context, Some(native))) = context.as_ref() else {
                            return Err(DurabilityError::InvalidStoredState);
                        };
                        let tuple = reward_tuple.ok_or(DurabilityError::InvalidStoredState)?;
                        if !super::super::quest_world_callback::floor_reward::write(
                            &mut tx, permit, &recovery, &node, fence, &request, world,
                            context, native, tuple,
                        ).await? {
                            tx.rollback().await?;
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                    }
                    // The same native receipt that owns shared Hive/Deeplings credit
                    // also owns personal progress in this World occurrence. Historical
                    // replay returned earlier, so it cannot attach to a later save.
                    if inactive_outcome.is_none() && (save_event_epoch.is_some() || transition.world_change.is_some())
                        || oteryn_gameplay_quests::quest::shared_world_progress::records_counter_progress(transition)
                    {
                        let projected = sqlx::query("INSERT INTO game_character_event_quest_progress(character_id,world_id,reset_epoch,committed_character_revision,quest_key,transition_key,completes,track_keys,values_after) SELECT r.character_id,a.world_id,a.reset_epoch,r.committed_character_revision,r.quest_key,r.transition_key,r.completes,r.track_keys,r.values_after FROM game_character_quest_receipts r JOIN game_world_reset_active a ON a.world_id=encode($3,'hex')::uuid WHERE r.character_id=encode($1,'hex')::uuid AND r.committed_character_revision=$2::text::numeric AND ($4::text IS NULL OR a.reset_epoch=$4::text::numeric)")
                            .bind(id).bind(&committed).bind(fence.runtime_scope.world_id().as_bytes().as_slice()).bind(save_event_epoch.as_deref())
                            .execute(&mut *tx).await?;
                        if projected.rows_affected() != 1 {
                            tx.rollback().await?;
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                    }
                    if let Some(progress) = &scenario_progress {
                        progress.write(&mut tx, fence.runtime_scope.world_id()).await?;
                    }
                    if let Some(input)=&flame {
                        super::rotten_flame::record(&mut tx,fence,input,&binding).await?;
                    }
                    for change in &changes {
                        let written = sqlx::query(
                            "INSERT INTO game_character_quest_tracks(character_id, track_key, \
                               quest_key, value, committed_character_revision) \
                             VALUES (encode($1,'hex')::uuid, $2, $3, $4, \
                               $5::text::numeric(20,0)) \
                             ON CONFLICT (character_id, track_key) DO UPDATE \
                               SET value = EXCLUDED.value, \
                                   committed_character_revision = \
                                     EXCLUDED.committed_character_revision",
                        )
                        .bind(id)
                        .bind(&change.track)
                        .bind(quest)
                        .bind(change.after)
                        .bind(&committed)
                        .execute(&mut *tx)
                        .await?;
                        if written.rows_affected() != 1 {
                            return Err(DurabilityError::InvalidStoredState);
                        }
                    }
                    let completed = completes.then_some(committed.as_str());
                    let written = if stored_state.is_some() {
                        sqlx::query(
                            "UPDATE game_character_quest_states \
                                SET committed_character_revision = $3::text::numeric(20,0), \
                                    completed_character_revision = coalesce(\
                                      completed_character_revision, $4::text::numeric(20,0)) \
                              WHERE character_id = encode($1,'hex')::uuid AND quest_key = $2",
                        )
                        .bind(id)
                        .bind(quest)
                        .bind(&committed)
                        .bind(completed)
                        .execute(&mut *tx)
                        .await?
                    } else {
                        sqlx::query(
                            "INSERT INTO game_character_quest_states(character_id, quest_key, \
                               pinned_content_revision, definition_hash, \
                               started_character_revision, completed_character_revision, \
                               committed_character_revision) \
                             VALUES (encode($1,'hex')::uuid, $2, $3, $4, \
                               $5::text::numeric(20,0), $6::text::numeric(20,0), \
                               $5::text::numeric(20,0))",
                        )
                        .bind(id)
                        .bind(quest)
                        .bind(&pin)
                        .bind(hash.as_slice())
                        .bind(&committed)
                        .bind(completed)
                        .execute(&mut *tx)
                        .await?
                    };
                    if written.rows_affected() != 1 {
                        return Err(DurabilityError::InvalidStoredState);
                    }
                    if completes && !super::counter_alias::apply(&mut tx, fence, &request, transition, &catalogue, &committed).await? {
                        tx.rollback().await?;
                        return Ok(Ok(super::stage_refusal::at_exit(&request)));
                    }
                    if let Some(world) = &callback
                        && !super::super::quest_world_callback::completion::apply(
                            &mut tx, fence, &request, world, &catalogue,
                        ).await?
                    {
                        tx.rollback().await?;
                        return Ok(Ok(super::stage_refusal::at_exit(&request)));
                    }
                    let experience = match reward_experience {
                        Some(amount) => Some(
                            insert_xp_obligation(
                                &mut tx,
                                character,
                                &request,
                                amount,
                                &pin,
                            )
                            .await?,
                        ),
                        None => None,
                    };
                    if let Some(claim) = obligation {
                        let consumed = sqlx::query(
                            "UPDATE game_character_quest_obligations \
                                SET state = 'CONSUMED', \
                                    updated_at = greatest(updated_at, \
                                      floor(extract(epoch FROM statement_timestamp())*1000)::bigint) \
                              WHERE claim_game_session_id = encode($1,'hex')::uuid \
                                AND claim_command_id = $2::text::numeric(20,0) \
                                AND state = 'PENDING'",
                        )
                        .bind(claim.game_session_id().as_bytes().as_slice())
                        .bind(claim.command_id().get().to_string())
                        .execute(&mut *tx)
                        .await?;
                        if consumed.rows_affected() != 1 {
                            return Err(DurabilityError::InvalidStoredState);
                        }
                    }
                    if let (Some(callback), Some((_, context, _))) = (&callback, &context) {
                        super::super::quest_monk_rewards::earn(&mut tx, fence, &request, callback,
                            &context.content_revision, achievement.as_ref()).await?;
                        super::super::quest_unnatural_selection::earn(&mut tx, fence, &request, callback,
                            &changes, dance_achievement.as_ref()).await?;
                    }
                    // Item custody participants finish before the account appearance lock.
                    if let Some(world) = &callback
                        && world.effects.mount_reward.is_some()
                    {
                        let Some(native) = context.as_ref().and_then(|(_, _, native)| *native) else {
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        };
                        if !super::super::quest_mount_rewards::earn(&mut tx, fence, &request, world, native, mount_achievement.as_ref()).await? {
                            tx.rollback().await?;
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                    }
                    if request.transition_key == WRITER.palace.orchid {
                        super::lost_palace_raider::earn(&mut tx, character).await?;
                    }
                    super::hero_of_bounac::earn(&mut tx, fence, &request, &changes, lionheart.as_ref()).await?;
                    super::world_change_journal_rewards::earn(&mut tx, fence, &request, &catalogue,
                        &changes, native.is_some(), journal_achievement.as_ref()).await?;
                    super::planegazer_finale::earn(&mut tx, fence, &request, &changes).await?;
                    super::wrath_sleeping_dragon::earn(&mut tx, fence, &request, &changes, wayfarer.as_ref()).await?;
                    if let Some(plan) = &grizzly_plan {
                        grizzly::earn(&mut tx, character, &request, plan, &content_revision).await?;
                    }
                    if let Some((_, context)) = grizzly_boss.as_ref() {
                        grizzly_boss::earn(&mut tx, fence, &request, context).await?;
                    }
                    if timer_recipe.is_some() { server_timer::audit(&mut tx,&request).await?; }
                    if let Some(callback) = &reward_callback {
                        map_marks::record(&mut tx, fence, callback, committed_revision).await?;
                    }
                    // Take the admission snapshot after all potentially blocking progress
                    // writes. A refusal rolls back the receipt and every track change.
                    if let Some(gate) = progress_gate {
                        let Some((permit, world, _)) = context.as_ref() else { return Err(DurabilityError::InvalidStoredState); };
                        if !super::super::quest_world_callback::context_is_current(&mut tx, permit, fence, world).await? {
                            tx.rollback().await?;
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                        let observed = super::super::quest_world_callback::shared_count::observe(
                            &mut tx, fence, gate, world,
                        ).await?;
                        if !observed.personal_completion && observed.count < gate.required {
                            tx.rollback().await?;
                            return Ok(Ok(super::stage_refusal::at_exit(&request)));
                        }
                    }
                    let committed = CommittedQuestTransition {
                        hoard_reward,
                        reward_roll,
                        character_id: character,
                        cause: request.cause,
                        transition_key: request.transition_key,
                        quest_key: quest.to_owned(),
                        original_character_revision: fence.expected_character_revision,
                        committed_character_revision: CharacterRevision::new(committed_revision)
                            .map_err(|_| DurabilityError::InvalidStoredState)?,
                        pinned_content_revision: pin,
                        definition_hash: hash,
                        completes,
                        changes,
                        experience,
                    };
                    if let Some(row) = &owed_row
                        && !super::collect_outcome::mark_paid(&mut tx, character.as_bytes(), row).await?
                    {
                        return Err(DurabilityError::InvalidStoredState);
                    }
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(Ok(QuestTransitionOutcome::Committed(committed)))
                })
            })
            .await?
    }
}
