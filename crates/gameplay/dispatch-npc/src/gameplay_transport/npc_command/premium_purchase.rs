//! NPC Premium service composition. The Character slot covers live checks, gate and COMMIT.
use super::host::{NpcHost, NpcOwner, UseCommand};
use super::*;
use crate::content::npc_catalogue::premium_services::PremiumNpcService;
use crate::durability::item_fee_burn::FeeChangeFacts;
use crate::durability::npc_purchase::{
    NpcPurchaseRequest, PurchaseOutcome, PurchaseReceipt, PurchaseRefusal, PurchaseService,
    QuestBlessingOffer, quest_blessing_price,
};
use crate::foundation::{CommandId, CommandRef};

#[derive(Clone)]
pub(super) struct PendingPurchase {
    service: PremiumNpcService,
    quest_stage: Option<QuestBlessingOffer>,
    context: (u64, u64, String),
    npc: EntityRef,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    opened: u64,
    node: ([u8; 16], u64),
}

pub(super) enum Step {
    Reply(String),
    QuoteWisdom(Box<PendingPurchase>),
    Buy(Box<PendingPurchase>),
}

pub(super) fn prepare<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: &NpcTalkIntent,
    runtime: &ChannelRuntimeV1,
    quest_level: Option<u32>,
) -> Option<Step> {
    let context = admission.host.npc_conversations().current_npc(
        admission.host.chat(),
        runtime,
        actor,
        command.game_session_id,
        intent,
    )?;
    let book = admission.host.chat().npc_talk()?;
    let entry = book.get(&context.2)?;
    let quest_callback = quest_callback(admission, &context.2, &intent.text);
    let quest_tracks = quest_callback.and_then(|(catalogue, _)| {
        admission
            .host
            .quest_sessions()
            .lock()
            .ok()?
            .get(&command.game_session_id)?
            .copy
            .as_ref()?
            .read_tracks(catalogue)
    });
    let mut sessions = admission.host.npc_conversations().sessions.lock().ok()?;
    let state = sessions.get_mut(&command.game_session_id)?;
    let pending = state.premium.take();
    let now = admission.host.owner_now().get();
    if intent.text.trim_matches(' ').eq_ignore_ascii_case("yes") {
        if let Some(pending) = pending {
            let valid = pending.context == context
                && pending.npc == intent.npc_actor
                && Some(pending.fence) == command.item_fence
                && pending.quest_stage.as_ref().is_none_or(|offer| {
                    admission
                        .quest_catalogue
                        .as_ref()
                        .is_some_and(|current| std::sync::Arc::ptr_eq(current, &offer.catalogue))
                })
                && pending.node
                    == (
                        *admission.holder.fact().node_id().as_bytes(),
                        admission.holder.fact().registration_revision(),
                    )
                && now >= pending.opened
                && now - pending.opened < 30_000_000;
            return Some(if valid {
                Step::Buy(Box::new(pending))
            } else {
                Step::Reply("The offer has expired.".into())
            });
        }
        return None;
    }
    let (service, quest_stage, line) = if let Some((catalogue, callback)) = quest_callback {
        let terms = callback.blessing_purchase.as_ref()?;
        let transition = catalogue.transition(&callback.key)?;
        if catalogue.evaluate(transition, &quest_tracks?, 0).is_err() {
            return Some(Step::Reply("You have another stop to make first.".into()));
        }
        let source = entry
            .premium_services
            .iter()
            .find(|service| match service {
                PremiumNpcService::PhoenixPreparation => {
                    terms.service
                        == crate::content::npc_catalogue::premium_services::PHOENIX_PREPARATION
                }
                PremiumNpcService::Blessing(blessing) => blessing.service == terms.service,
                _ => false,
            })?;
        let (price, line) = match source {
            PremiumNpcService::Blessing(blessing) => {
                let price =
                    quest_blessing_price(blessing.price(quest_level?), terms.discount_gold)?;
                (
                    price,
                    format!(
                        "Will you continue? {} costs {price} gold if you do not already hold it.",
                        blessing.name
                    ),
                )
            }
            _ => (0, oteryn_gameplay_npc::npc_promotion::prompt(source)),
        };
        (
            source,
            Some(QuestBlessingOffer {
                catalogue: catalogue.clone(),
                transition: callback.key.clone(),
                price,
            }),
            line,
        )
    } else {
        let source =
            oteryn_gameplay_npc::npc_promotion::select(&intent.text, &entry.premium_services)?;
        (
            source,
            None,
            oteryn_gameplay_npc::npc_promotion::prompt(source),
        )
    };
    let fence = command.item_fence?;
    state.bank = None;
    let wisdom = quest_stage.is_none()
        && matches!(service, PremiumNpcService::Blessing(blessing)
            if blessing.service == "oteryn:service.blessing.the_wisdom_of_solitude");
    let pending = PendingPurchase {
        service: service.clone(),
        quest_stage,
        context,
        npc: intent.npc_actor,
        fence,
        opened: now,
        node: (
            *admission.holder.fact().node_id().as_bytes(),
            admission.holder.fact().registration_revision(),
        ),
    };
    if wisdom {
        return Some(Step::QuoteWisdom(Box::new(pending)));
    }
    state.premium = Some(pending);
    Some(Step::Reply(line))
}

pub(super) fn quest_callback<'a, H: NpcHost>(
    admission: &'a NpcOwner<'_, '_, '_, '_, H>,
    npc: &str,
    text: &str,
) -> Option<(
    &'a std::sync::Arc<oteryn_gameplay_quests::quest::QuestStateCatalogue>,
    &'a oteryn_gameplay_quests::quest::reward_callbacks::RewardCallback,
)> {
    let catalogue = admission.quest_catalogue.as_ref()?;
    let callback = catalogue
        .authored_bindings()?
        .reward_callbacks()
        .find(|callback| {
            callback.npc == npc
                && callback.blessing_purchase.is_some()
                && callback
                    .keywords
                    .iter()
                    .any(|keyword| text.trim().eq_ignore_ascii_case(keyword))
        })?;
    Some((catalogue, callback))
}

fn purchase_service(service: &PremiumNpcService) -> PurchaseService {
    match service {
        PremiumNpcService::PhoenixPreparation => PurchaseService::Blessing(
            crate::content::npc_catalogue::premium_services::PHOENIX_PREPARATION.into(),
        ),
        PremiumNpcService::Henricus => {
            PurchaseService::Blessing("oteryn:service.blessing.henricus".into())
        }
        PremiumNpcService::Promotion { service } => PurchaseService::Promotion(service.clone()),
        PremiumNpcService::Blessing(blessing) => {
            PurchaseService::Blessing(blessing.service.clone())
        }
    }
}

async fn quote_wisdom<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    intent: &NpcTalkIntent,
    mut pending: PendingPurchase,
) -> Option<NpcTalkOutcome> {
    use crate::durability::character_progression::CharacterProgressionError;

    let PremiumNpcService::Blessing(blessing) = &pending.service else {
        return None;
    };
    let session = pending.fence.game_session_id;
    let held = {
        let runtime = admission.runtime.lock().await;
        super::held_level(admission, &runtime, actor, session)
    };
    let level = match held {
        Some(level) => level,
        None => {
            super::host::AdmissionRetryBudget::for_command(admission.root)
                .retry_command_guard(async || {
                    match admission
                        .root
                        .read_character_progression(admission.character, pending.fence.character_id)
                        .await
                    {
                        Ok(progression) => Ok(progression),
                        Err(CharacterProgressionError::Unavailable(error)) => Err(error),
                        Err(_) => Ok(None),
                    }
                })
                .await
                .ok()??
                .level
        }
    };
    let price = blessing.price(level);
    let (runtime, spell_states) = super::host::lock_runtime_and_spell_states(
        &admission.runtime,
        admission.host.spell_states(),
    )
    .await;
    let conversations = admission.host.npc_conversations();
    if conversations
        .current_npc(admission.host.chat(), &runtime, actor, session, intent)
        .as_ref()
        != Some(&pending.context)
        || spell_states.is_dead(actor)
        || !runtime
            .player_control_facts(actor, session)
            .is_ok_and(|facts| facts.control_loss.is_none())
    {
        return None;
    }
    let mut sessions = conversations.sessions.lock().ok()?;
    pending.opened = admission.host.owner_now().get();
    sessions.get_mut(&session)?.premium = Some(pending);
    // Crystal's Eremo wording, using the Global price curve shared by settlement.
    Some(NpcConversations::bank_reply(
        intent,
        format!(
            "Would you like to receive that protection for a sacrifice of {price} gold, child?"
        ),
    ))
}

/// A read that failed before the purchase answers "try again", so the offer stays open. The
/// next "yes" proves its context, fence and age again.
fn keep_offer<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    session: GameSessionId,
    pending: PendingPurchase,
) {
    if let Ok(mut sessions) = admission.host.npc_conversations().sessions.lock()
        && let Some(state) = sessions.get_mut(&session)
    {
        state.premium.get_or_insert(pending);
    }
}

/// The stored facts a purchase is built from. A refusal names the read that ended it.
async fn read_facts<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    command: UseCommand,
    budget: &super::host::AdmissionRetryBudget<'_>,
) -> Result<
    (
        crate::durability::character_progression::CurrentCharacterGameplayFence,
        Option<crate::durability::item_transfer::CharacterBackpack>,
    ),
    (NpcReadRefusal, &'static str),
> {
    let fence = super::read_npc_quest_fence(admission, command, budget)
        .await
        .map_err(|error| (error, "premium_purchase_fence"))?;
    let backpack = super::observe_npc_backpack(admission, fence.character_id, budget)
        .await
        .map_err(|error| (error, "premium_purchase_backpack"))?;
    Ok((fence, backpack))
}

/// One confirmed purchase as every attempt of it sends it: the same occurrence each time.
struct Purchase<'a> {
    account: [u8; 16],
    fence: crate::durability::character_progression::CurrentCharacterGameplayFence,
    request: NpcPurchaseRequest,
    gate: &'a super::host::SpellPremiumCoordinator,
}

/// Why a purchase ended before its write was sent.
enum NotStarted {
    TradeOpened,
    Unavailable(crate::durability::DurabilityError, &'static str),
}

/// Commits a confirmed purchase, waiting its turn for the holder. An owner of the Channel's lane
/// may not wait for the holder, so an attempt under the lane is a single short try that any
/// other owner beats. A refused attempt therefore gives the lane, the Character slot and the
/// Premium snapshot back, queues for the holder, and takes them again when it is served. Only a
/// refused checkout is repeated: it proves that nothing was sent.
async fn commit_in_turn<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    command: UseCommand,
    purchase: Purchase<'_>,
    slot: crate::durability::character_revision_sequencer::RevisionSlot,
    lane: Option<crate::durability::spell_owner_commit::SpellLanePermit>,
) -> Result<
    (
        crate::durability::character_revision_sequencer::RevisionSlot,
        Option<crate::durability::spell_owner_commit::SpellLanePermit>,
        Result<
            PurchaseOutcome,
            crate::durability::character_progression::CharacterProgressionError,
        >,
    ),
    NotStarted,
> {
    use super::host::{Part, Whose};
    use crate::durability::DurabilityError;
    use crate::durability::character_progression::CharacterProgressionError;
    let session = command.game_session_id;
    let under_lane = lane.is_some();
    let mut held = Some((slot, lane));
    super::host::with_fresh_command_window(async {
        let budget = super::host::AdmissionRetryBudget::for_command(admission.root);
        loop {
            let first = held.take();
            // Its caller decides whether a refusal still counts, once no attempt is left.
            let (attempt, flagged) = super::host::observe_parking(Box::pin(async {
                let (mut slot, lane) = match first {
                    Some(held) => held,
                    None => {
                        let lane = if under_lane {
                            Some(admission.host.cast_spell_lane_permit().await.map_err(|error| {
                                NotStarted::Unavailable(error, "premium_purchase_lane")
                            })?)
                        } else {
                            None
                        };
                        // A trade may have opened while the lane was free.
                        if !admission.host.trade_physical_service(session) {
                            return Err(NotStarted::TradeOpened);
                        }
                        let slot = admission
                            .revision_sequencer
                            .acquire(purchase.fence.character_id)
                            .await;
                        (slot, lane)
                    }
                };
                let Ok(publication) = tokio::time::timeout_at(
                    budget.deadline,
                    purchase
                        .gate
                        .consumer()
                        .lock_snapshot_publication(purchase.account),
                )
                .await
                else {
                    return Err(NotStarted::Unavailable(
                        DurabilityError::RootPassDeadlineExceeded,
                        "premium_purchase_snapshot",
                    ));
                };
                // The one command that promotes a Character.
                let writing = admission
                    .host
                    .owner_copies()
                    .writing(Whose::Session(session), Part::Access);
                let result = slot
                    .commit_npc_purchase(
                        admission.root,
                        admission.character,
                        admission.holder,
                        purchase.fence,
                        purchase.request.clone(),
                        purchase.gate,
                    )
                    .await;
                drop(writing);
                drop(publication);
                match result {
                    Err(CharacterProgressionError::Unavailable(error))
                        if error.is_holder_unavailable() =>
                    {
                        Err(NotStarted::Unavailable(error, "premium_purchase_commit"))
                    }
                    result => Ok((slot, lane, result)),
                }
            }))
            .await;
            if matches!(&attempt, Err(NotStarted::Unavailable(error, _)) if error.is_holder_unavailable())
            {
                if budget
                    .retries_unavailable(super::host::AdmissionRefusal::Unavailable)
                    .await
                {
                    continue;
                }
                if let Some(busy) = flagged {
                    super::host::flag_busy(busy);
                }
            }
            return attempt;
        }
    })
    .await
}

pub(super) async fn apply<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: NpcTalkIntent,
    step: Step,
    trade_permit: Option<crate::durability::spell_owner_commit::SpellLanePermit>,
) -> NpcTalkOutcome {
    let pending = match step {
        Step::Reply(line) => return NpcConversations::bank_reply(&intent, line),
        Step::QuoteWisdom(pending) => {
            return quote_wisdom(admission, actor, &intent, *pending)
                .await
                .unwrap_or_else(|| NpcTalkOutcome::only(NpcIntentDisposition::Rejected));
        }
        Step::Buy(pending) => *pending,
    };
    let rejected = || NpcTalkOutcome::only(NpcIntentDisposition::Rejected);
    let unknown = || NpcTalkOutcome {
        unknown: true,
        ..rejected()
    };
    let Ok(id) = CommandId::new(command.command_id) else {
        return rejected();
    };
    let reference = CommandRef::new(command.game_session_id, id);
    #[cfg(any(test, feature = "test-support"))]
    if let Ok(gate) = super::PREMIUM_PURCHASE_READS.try_with(Clone::clone) {
        gate.0.notify_one();
        gate.1.notified().await;
    }
    let slot = admission
        .revision_sequencer
        .acquire(pending.fence.character_id)
        .await;
    let holder_budget = super::host::AdmissionRetryBudget::for_command(admission.root);
    let facts = read_facts(admission, command, &holder_budget).await;
    let (facts, slot, holder_budget, trade_permit) = if matches!(
        &facts,
        Err((NpcReadRefusal::Durability(error), _)) if holder_refused(error)
    ) {
        // Nothing is written yet and only the holder is missing. Wait for it once more, as
        // long as a reconnect would, without the Channel's lane or the Character slot.
        drop(holder_budget);
        drop(slot);
        drop(trade_permit);
        let facts =
            super::host::with_fresh_window(crate::durability::ROOT_RECOVERY_WINDOW, async {
                let budget = super::host::AdmissionRetryBudget::for_command(admission.root);
                read_facts(admission, command, &budget).await
            })
            .await;
        let permit = if facts.is_ok() {
            match admission.host.cast_spell_lane_permit().await {
                Ok(permit) => Some(permit),
                Err(error) => {
                    keep_offer(admission, command.game_session_id, pending);
                    return NpcReadRefusal::Durability(error).reply(
                        &intent,
                        command,
                        "premium_purchase_lane",
                    );
                }
            }
        } else {
            None
        };
        // A trade may have opened while the lane was free.
        if !admission
            .host
            .trade_physical_service(command.game_session_id)
        {
            return rejected();
        }
        let slot = admission
            .revision_sequencer
            .acquire(pending.fence.character_id)
            .await;
        let budget = super::host::AdmissionRetryBudget::for_command(admission.root);
        (facts, slot, budget, permit)
    } else {
        (facts, slot, holder_budget, trade_permit)
    };
    let (fence, current) = match facts {
        Ok(facts) => facts,
        Err((error, stage)) => {
            keep_offer(admission, command.game_session_id, pending);
            return error.reply(&intent, command, stage);
        }
    };
    if fence.item_fence() != pending.fence {
        return rejected();
    }
    let runtime = admission.runtime.lock().await;
    if admission.host.npc_conversations().current_npc(
        admission.host.chat(),
        &runtime,
        actor,
        command.game_session_id,
        &intent,
    ) != Some(pending.context.clone())
    {
        return rejected();
    }
    let Some((gold, platinum, crystal)) = bank_coin_definitions(admission, &runtime) else {
        return rejected();
    };
    let Some(index) = super::host::pinned_index(&runtime, admission.active_generation) else {
        return rejected();
    };
    let Some(default_backpack_revision) = index.revision("oteryn:item.tibia.i2854") else {
        return rejected();
    };
    let default_backpack = crate::durability::item_mint::TypedDefinitionRef {
        family: "Item".into(),
        production_key: "oteryn:item.tibia.i2854".into(),
        revision_ref: default_backpack_revision.into(),
    };
    drop(runtime);
    let Some(native) = admission
        .active_generation
        .and_then(crate::content::ActiveGeneration::native_gameplay)
    else {
        return rejected();
    };
    let definition = current
        .as_ref()
        .map(|current| &current.backpack.definition)
        .unwrap_or(&default_backpack);
    let Ok(backpack) = super::host::generation_item_facts(native, definition) else {
        return rejected();
    };
    let service = purchase_service(&pending.service);
    let derive = |slot: u8| {
        let tag = format!("oteryn:npc-premium-purchase:v1:{}:{slot}", service.key());
        super::super::npc_trade_command::derived(
            tag.as_bytes(),
            command.game_session_id,
            command.command_id,
        )
    };
    let Some(account) = admission.host.premium_account(command.game_session_id) else {
        return rejected();
    };
    let request = NpcPurchaseRequest {
        command: reference,
        occurrence: derive(0),
        transaction_id: derive(1),
        event_id: derive(2),
        account,
        npc_key: pending.context.2.clone(),
        npc_identity: intent.npc_actor.identity,
        npc_generation: intent.npc_actor.generation,
        service: service.clone(),
        quest_stage: pending.quest_stage.clone(),
        coins: FeeChangeFacts {
            item_instance_ids: [derive(3), derive(4)],
            gold,
            platinum,
            crystal,
            backpack,
        },
        expected_backpack: current
            .as_ref()
            .map(|current| current.backpack.item_instance_id),
        occurred_at_unix_ms: super::super::npc_trade_command::unix_ms_now(),
    };
    let Some(gate) = admission.premium_coordinator else {
        return rejected();
    };
    #[cfg(any(test, feature = "test-support"))]
    if let Ok(gate) = super::PREMIUM_PURCHASE_COMMIT.try_with(Clone::clone) {
        gate.0.notify_one();
        gate.1.notified().await;
    }
    drop(holder_budget);
    let purchase = Purchase {
        account,
        fence,
        request,
        gate,
    };
    let (slot, _trade_permit, result) =
        match commit_in_turn(admission, command, purchase, slot, trade_permit).await {
            Ok(settled) => settled,
            Err(NotStarted::TradeOpened) => return rejected(),
            Err(NotStarted::Unavailable(error, stage)) => {
                keep_offer(admission, command.game_session_id, pending);
                return NpcReadRefusal::Durability(error).reply(&intent, command, stage);
            }
        };
    match result {
        Ok(PurchaseOutcome::Committed(receipt)) => {
            drop(slot);
            if matches!(&receipt.service, PurchaseService::Promotion(_)) {
                // GEM_INIT uses the same Character sequencer as the purchase.
                let _ = Box::pin(
                    admission
                        .host
                        .initialize_atelier_session(fence.item_fence()),
                )
                .await;
            }
            if receipt.quest_transition.is_some() {
                Box::pin(
                    admission
                        .host
                        .refresh_quest_session(command.game_session_id, false),
                )
                .await;
            }
            completion(admission, &intent, &receipt)
        }
        Ok(PurchaseOutcome::Refused(reason)) => NpcConversations::bank_reply(
            &intent,
            match reason {
                PurchaseRefusal::NotEligible
                    if service.key() == "oteryn:service.blessing.henricus" =>
                {
                    "You must complete The Inquisition Quest first."
                }
                PurchaseRefusal::NotEligible => "You are not eligible for this service yet.",
                PurchaseRefusal::AlreadyHeld
                    if service.key() == "oteryn:service.blessing.henricus" =>
                {
                    "You already have all five regular blessings."
                }
                PurchaseRefusal::PartialOwnership => {
                    "You already have a regular blessing. I can only provide the complete set."
                }
                PurchaseRefusal::AlreadyHeld => "You already have this blessing.",
                PurchaseRefusal::PremiumRequired => "You need current Premium for this service.",
                PurchaseRefusal::QuestOfferChanged => "The price changed. Ask for a new offer.",
                PurchaseRefusal::InsufficientFunds => {
                    "You do not have enough gold for this service."
                }
            }
            .into(),
        ),
        Err(crate::durability::character_progression::CharacterProgressionError::Unavailable(
            _,
        )) => unknown(),
        Err(error) => {
            super::host::operator_event(&format!("npc_premium_purchase_refused reason={error}"));
            rejected()
        }
    }
}

fn completion<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    intent: &NpcTalkIntent,
    receipt: &PurchaseReceipt,
) -> NpcTalkOutcome {
    let preparation = receipt.service.key()
        == crate::content::npc_catalogue::premium_services::PHOENIX_PREPARATION;
    let line = match receipt.service {
        PurchaseService::Blessing(_) if preparation => {
            "You are prepared. Ask Pydar for the Spark of the Phoenix."
        }
        PurchaseService::Promotion(_) => "You are now promoted.",
        PurchaseService::Blessing(ref key) if key == "oteryn:service.blessing.henricus" => {
            "You have received the blessings of the Inquisition."
        }
        PurchaseService::Blessing(_)
            if receipt.quest_transition.is_some() && receipt.price == 0 =>
        {
            "You already hold this blessing. Continue your pilgrimage."
        }
        PurchaseService::Blessing(_) => "You have received the blessing.",
    };
    let line = receipt
        .quest_transition
        .as_deref()
        .and_then(|key| {
            admission
                .quest_catalogue
                .as_ref()?
                .authored_bindings()?
                .reward_callbacks()
                .find(|callback| callback.key == key)
        })
        .map_or_else(
            || line.to_owned(),
            |callback| format!("{line} {}", callback.reply.join(" ")),
        );
    NpcTalkOutcome {
        inventory_changed: receipt.price > 0,
        ..NpcConversations::bank_reply(intent, line)
    }
}

pub async fn resume_premium_talk<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    _actor: ExactActorRef,
    command: UseCommand,
) -> Option<NpcTalkOutcome> {
    let (fence, reference) = match retained_bank_key(&command) {
        Ok(Some(key)) => key,
        Ok(None) => return None,
        Err(_) => return Some(held_bank_outcome()),
    };
    let _slot = admission
        .revision_sequencer
        .acquire(fence.character_id)
        .await;
    match admission
        .root
        .reconcile_premium_purchase(admission.character, admission.holder, fence, reference)
        .await
    {
        Ok(Some(receipt)) => {
            drop(_slot);
            if receipt.quest_transition.is_some() {
                Box::pin(
                    admission
                        .host
                        .refresh_quest_session(command.game_session_id, false),
                )
                .await;
            }
            Some(completion(
                admission,
                &NpcTalkIntent {
                    npc_actor: EntityRef {
                        identity: receipt.npc_identity,
                        generation: receipt.npc_generation,
                    },
                    text: String::new(),
                },
                &receipt,
            ))
        }
        Ok(None) => None,
        Err(_) => Some(held_bank_outcome()),
    }
}

pub async fn resume_npc_talk<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: UseCommand,
) -> Option<NpcTalkOutcome> {
    if let Some(outcome) = super::marriage::replay(admission, command, None).await {
        return Some(outcome);
    }
    if let Some(outcome) = super::seasonal::resume(admission, actor, command).await {
        return Some(outcome);
    }
    if let Some(outcome) = super::world_contributions::resume(admission, actor, command).await {
        return Some(outcome);
    }
    if let Some(outcome) = super::carried_demand::resume(admission, actor, command).await {
        return Some(outcome);
    }
    if let Some(outcome) = super::grizzly::resume(admission, actor, command).await {
        return Some(outcome);
    }
    if let Some(outcome) = super::catalogue::resume(admission, command, None).await {
        return Some(outcome);
    }
    if let Some(outcome) = super::quest_dialogue::resume(admission, command).await {
        return Some(outcome);
    }
    if let Some(outcome) = super::endgame::resume(admission, command).await {
        return Some(outcome);
    }
    if let Some(outcome) = super::monk::resume(admission, command, false).await {
        return Some(outcome);
    }
    if let Some(outcome) = super::viola::resume(admission, command).await {
        return Some(outcome);
    }
    if let Some(outcome) = super::catalogue::resume(admission, command, None).await {
        return Some(outcome);
    }
    if let Some(outcome) = super::classic_quests::resume(admission, command).await {
        return Some(outcome);
    }
    if let Some(outcome) = super::liquid_black::resume(admission, command, None).await {
        return Some(outcome);
    }
    if let Some(outcome) = super::threatened_dreams::resume(admission, command, None).await {
        return Some(outcome);
    }
    if let Some(outcome) = admission.resume_paid_travel(actor, command).await {
        return Some(outcome);
    }
    if let Some(outcome) = resume_premium_talk(admission, actor, command).await {
        return Some(outcome);
    }
    if let Some(outcome) = super::coin_exchange::resume(admission, actor, command).await {
        return Some(outcome);
    }
    if let Some(outcome) = super::bank_robbery::replay(admission, actor, command, None).await {
        return Some(outcome);
    }
    super::resume_bank_talk(admission, actor, command).await
}
