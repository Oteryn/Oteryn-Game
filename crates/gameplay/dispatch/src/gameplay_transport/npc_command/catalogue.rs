//! Ordered source NPC storage branches on the established talk and receipt owners.
use super::super::{ComposedFreshAdmission, connection::UseCommand};
use super::*;
use crate::domain::CharacterId;
use crate::durability::quest_state::{
    QuestTransitionOutcome,
    npc_program::{self, NpcProgramRequest},
};
use crate::foundation::{CommandId, CommandRef};
use oteryn_gameplay_quests::quest::npc_rules::{NpcRuleCatalog, NpcRuleEffect, NpcRuleTrigger};
use std::sync::Arc;

pub(in crate::gameplay_transport) mod teleport;

#[derive(Clone, Copy)]
pub(super) struct DialogueDamage {
    amount: u32,
    tutorial_hint: Option<u8>,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
}

type Context = (u64, u64, String);
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Conversation {
    context: Context,
    actor: ExactActorRef,
    npc: EntityRef,
    npc_actor: ExactActorRef,
    topic: i32,
}
#[derive(Clone)]
pub(super) enum Pending {
    Topic(Conversation),
    Commit {
        character: CharacterId,
        request: NpcProgramRequest,
        intent: NpcTalkIntent,
        next: Box<Conversation>,
        fallback_lines: Vec<String>,
        teleport: bool,
        damage: Option<DialogueDamage>,
        supersedes_topic: bool,
    },
}
pub(super) struct ReplyStep {
    lines: Vec<String>,
    end: bool,
    end_delay_ms: u64,
    previous: Option<Conversation>,
    next: Conversation,
    supersedes_topic: bool,
}
pub(super) enum Step {
    Reply(Box<ReplyStep>),
    Refused,
    Held,
    Commit(Box<CommitStep>),
}
pub(super) struct CommitStep {
    context: Context,
    previous: Option<Conversation>,
    next: Conversation,
    request: NpcProgramRequest,
    fallback_lines: Vec<String>,
    teleport: Option<oteryn_gameplay_quests::quest::npc_rules::NpcRulePosition>,
    magic: usize,
    damage: Option<DialogueDamage>,
    supersedes_topic: bool,
}

pub(super) fn awaiting_renown_amount(
    conversations: &NpcConversations,
    session: GameSessionId,
    context: &Context,
) -> bool {
    context.2 == DIALOGUE_ROUTES.gnomally
        && conversations.sessions.lock().is_ok_and(|sessions| {
            matches!(sessions.get(&session).and_then(|state| state.catalogue.as_ref()),
                Some(Pending::Topic(topic)) if topic.context == *context && topic.topic == DIALOGUE_ROUTES.renown_topic)
        })
}

pub(super) fn awaiting_gnomally_amount(
    state: &SessionNpc,
    context: &Context,
    actor: ExactActorRef,
    npc: EntityRef,
) -> bool {
    matches!(&state.catalogue, Some(Pending::Topic(p))
        if p.context == *context && p.actor == actor && p.npc == npc && p.topic == DIALOGUE_ROUTES.renown_topic)
}

/// The paid decline consumes the same source topic as the original dialogue.
pub(in crate::gameplay_transport) fn reset_travel_topic(
    conversations: &NpcConversations,
    session: GameSessionId,
    context: &Context,
) {
    if let Ok(mut sessions) = conversations.sessions.lock()
        && let Some(state) = sessions.get_mut(&session)
        && matches!(&state.catalogue, Some(Pending::Topic(topic)) if topic.context == *context)
    {
        state.catalogue = None;
    }
}

pub(super) async fn inventory(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: &NpcTalkIntent,
) -> Result<Option<npc_program::NpcProgramInventory>, NpcReadRefusal> {
    let npc = {
        let runtime = admission.runtime.lock().await;
        let Some(npc) =
            service_context::live_npc(&runtime, actor, command.game_session_id, intent.npc_actor)
        else {
            return Ok(None);
        };
        let Some(catalogue) = admission.quest_catalogue.as_ref() else {
            return Ok(None);
        };
        let Some(source) = NpcRuleCatalog::runtime()
            .map_err(|_| NpcReadRefusal::Unavailable)?
            .admitted_for_npc(&npc.key, catalogue)
            .map_err(|_| NpcReadRefusal::Unavailable)?
        else {
            return Ok(None);
        };
        // A recipe topic compares custody for any word, so an open topic there still reads.
        let recipe_topic = npc.key == oteryn_gameplay_quests::quest::hot_cuisine::NPC
            && admission
                .states
                .npc_conversations
                .sessions
                .lock()
                .map_err(|_| NpcReadRefusal::Unavailable)?
                .get(&command.game_session_id)
                .is_some_and(|state| matches!(&state.catalogue, Some(Pending::Topic(_))));
        if !npc_program::inventory_prefetch_required(&npc.key, &source)
            || !(recipe_topic || source.needs_custody(&npc.key, &intent.text))
        {
            return Ok(None);
        }
        npc.key.clone()
    };
    // A command without an item fence has no snapshot, as before; prepare
    // refuses only when its rule needs the inventory.
    let Some(expected) = command.item_fence else {
        return Ok(None);
    };
    let budget = super::super::AdmissionRetryBudget::for_command(admission.root);
    let fence = read_npc_quest_fence(admission, command, &budget).await?;
    if fence.item_fence() != expected {
        return Err(NpcReadRefusal::Stale);
    }
    let catalogue = admission
        .quest_catalogue
        .as_ref()
        .ok_or(NpcReadRefusal::Unavailable)?;
    let native = admission
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or(NpcReadRefusal::Unavailable)?;
    let reference = CommandRef::new(
        command.game_session_id,
        CommandId::new(command.command_id).map_err(|_| NpcReadRefusal::Stale)?,
    );
    let weights =
        super::super::item_ref_admission::NativeItemWeights(native).for_admission(admission);
    budget.retry_command_guard(async || {
        npc_read_attempt(admission.root.read_current_npc_program_inventory(
            admission.character, admission.holder, fence, reference, &npc, catalogue, &weights,
        ).await, progression_read_error)
    }).await.map_err(NpcReadRefusal::Durability)?
        .map(Some).map_err(|error| match error {
            crate::durability::character_progression::CharacterProgressionError::AuthorityRejected =>
                NpcReadRefusal::Stale,
            _ => NpcReadRefusal::Unavailable,
        })
}

pub(super) async fn appearance(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: &NpcTalkIntent,
) -> Result<Option<(std::collections::BTreeMap<u16, u8>, u8)>, NpcReadRefusal> {
    let needs = {
        let runtime = admission.runtime.lock().await;
        // A greeting establishes engagement later in talk_in. This prefetch is
        // read-only; prepare rechecks the engaged NPC before using the snapshot.
        let Some(npc) =
            service_context::live_npc(&runtime, actor, command.game_session_id, intent.npc_actor)
        else {
            return Ok(None);
        };
        NpcRuleCatalog::runtime()
            .map_err(|_| NpcReadRefusal::Unavailable)?
            .needs_appearance(&npc.key, &intent.text)
    };
    if !needs {
        return Ok(Some((Default::default(), 0)));
    }
    let budget = super::super::AdmissionRetryBudget::for_command(admission.root);
    let (outfits, sex) = read_appearance(admission, command, &budget).await?;
    Ok(Some((
        outfits,
        match sex {
            crate::domain::appearance::Sex::Female => 0,
            crate::domain::appearance::Sex::Male => 1,
        },
    )))
}

pub(super) async fn read_appearance(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    command: UseCommand,
    budget: &super::super::AdmissionRetryBudget<'_>,
) -> Result<
    (
        std::collections::BTreeMap<u16, u8>,
        crate::domain::appearance::Sex,
    ),
    NpcReadRefusal,
> {
    use crate::domain::appearance::AppearanceContent;
    use crate::durability::character_appearance::AppearanceWriteError;
    let (_, content) = admission
        .appearance_context()
        .ok_or(NpcReadRefusal::Unavailable)?;
    let fence = budget
        .retry_command_guard(async || {
            super::super::character_gameplay_fence::current_once(
                admission,
                command.game_session_id,
                false,
            )
            .await
        })
        .await
        .map_err(NpcReadRefusal::Durability)?
        .ok_or(NpcReadRefusal::Stale)?;
    if command
        .item_fence
        .is_some_and(|expected| expected != fence.item_fence())
    {
        return Err(NpcReadRefusal::Stale);
    }
    let state = budget
        .retry_command_guard(async || {
            npc_read_attempt(
                admission
                    .root
                    .read_current_character_appearance_state(
                        admission.character,
                        admission.holder,
                        fence,
                        content.earned_grant_keys(),
                    )
                    .await,
                |error| match error {
                    AppearanceWriteError::Unavailable(error) => Some(error),
                    AppearanceWriteError::Fence(error) => progression_read_error(error),
                    _ => None,
                },
            )
        })
        .await
        .map_err(NpcReadRefusal::Durability)?
        .map_err(|error| match error {
            AppearanceWriteError::Unavailable(error)
            | AppearanceWriteError::Fence(
                crate::durability::character_progression::CharacterProgressionError::Unavailable(
                    error,
                ),
            ) => NpcReadRefusal::Durability(error),
            AppearanceWriteError::Fence(_) => NpcReadRefusal::Stale,
            _ => NpcReadRefusal::Unavailable,
        })?;
    Ok((
        crate::durability::character_appearance::npc_outfits::snapshot(&content, &state.earned),
        state.sex,
    ))
}

pub(super) async fn discovery(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: &NpcTalkIntent,
) -> Option<(CharacterId, std::collections::BTreeSet<u32>)> {
    {
        let runtime = admission.runtime.lock().await;
        let npc =
            service_context::live_npc(&runtime, actor, command.game_session_id, intent.npc_actor)?;
        let source = NpcRuleCatalog::runtime()
            .ok()?
            .admitted_for_npc(&npc.key, admission.quest_catalogue.as_ref()?)
            .ok()??;
        if !source.needs_cyclopedia(&npc.key, &intent.text) {
            return None;
        }
    }
    let fence =
        super::super::character_gameplay_fence::current(admission, command.game_session_id, false)
            .await?;
    if Some(fence.item_fence()) != command.item_fence {
        return None;
    }
    let membership = admission.npc_cyclopedia_membership()?;
    let mut slot = admission
        .revision_sequencer
        .acquire(fence.character_id)
        .await;
    let mut fence = fence;
    fence.expected_character_revision = slot
        .cursor(admission.root, admission.character)
        .await
        .ok()?;
    let areas = admission
        .root
        .read_npc_cyclopedia_areas(admission.character, admission.holder, fence, &membership)
        .await
        .ok()?;
    Some((fence.character_id, areas))
}

#[allow(
    clippy::too_many_arguments,
    reason = "NPC source preview includes a separately fenced appearance snapshot"
)]
pub(super) fn prepare(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: &NpcTalkIntent,
    runtime: &ChannelRuntimeV1,
    ordinary: &NpcTalkOutcome,
    stag_beaks: Option<&crate::durability::stag_beaks::StagBeakPreview>,
    appearance: Option<&(std::collections::BTreeMap<u16, u8>, u8)>,
    inventory: Option<&npc_program::NpcProgramInventory>,
    discovery: Option<(CharacterId, std::collections::BTreeSet<u32>)>,
) -> Option<Step> {
    let context = admission.states.npc_conversations.current_npc(
        &admission.states.chat,
        runtime,
        actor,
        command.game_session_id,
        intent,
    )?;
    let catalogue = admission.quest_catalogue.as_ref()?;
    let source = NpcRuleCatalog::runtime()
        .ok()?
        .admitted_for_npc(&context.2, catalogue)
        .ok()??;
    if !source
        .programs()
        .iter()
        .any(|p| p.document.rules.iter().any(|r| r.npc == context.2))
    {
        return None;
    }
    let mut tracks = {
        let sessions = admission.states.quest_sessions.lock().ok()?;
        let copy = sessions.get(&command.game_session_id)?.copy.as_ref()?;
        let mut tracks = copy.read_tracks(catalogue)?;
        for (quest, state) in copy.states() {
            if let Some(defaults) = oteryn_gameplay_quests::quest::npc_rules::legacy_defaults(
                catalogue,
                quest,
                &state.definition_hash,
            ) {
                for (key, value) in defaults {
                    tracks.entry(key.clone()).or_insert(*value);
                }
            }
        }
        tracks
    };
    let player_name = admission.states.chat.speaker_name(command.game_session_id);
    if context.2 == crate::durability::stag_beaks::HARTFORD {
        tracks.insert(crate::durability::stag_beaks::BEAKS.into(), 0);
        if let Some(proof) = stag_beaks {
            proof
                .overlay(command.item_fence?.character_id, &mut tracks)
                .ok()?;
        }
    }
    let mut sessions = admission.states.npc_conversations.sessions.lock().ok()?;
    let state = sessions.get_mut(&command.game_session_id)?;
    if state.quest_dialogue.has_pending_value()
        || matches!(state.catalogue, Some(Pending::Commit { .. }))
    {
        return Some(Step::Held);
    }
    let previous = match &state.catalogue {
        Some(Pending::Topic(p))
            if p.context == context && p.actor == actor && p.npc == intent.npc_actor =>
        {
            Some(p.clone())
        }
        _ => None,
    };
    if previous.is_none() {
        state.catalogue = None;
    }
    let greeting = intent
        .text
        .split(|c: char| !c.is_ascii_alphabetic())
        .any(|word| {
            ["hi", "hello", "hail"]
                .iter()
                .any(|g| word.eq_ignore_ascii_case(g))
        })
        && !source
            .matches_player_name_message(
                &context.2,
                &intent.text,
                previous.as_ref().map_or(0, |p| p.topic),
                player_name.as_deref(),
            )
            .ok()?;
    let mut request = NpcProgramRequest {
        command: CommandRef::new(
            command.game_session_id,
            CommandId::new(command.command_id).ok()?,
        ),
        npc: context.2.clone(),
        trigger: if greeting {
            NpcRuleTrigger::Greet
        } else {
            NpcRuleTrigger::Say
        },
        message: intent.text.clone(),
        topic: if greeting {
            0
        } else if [DIALOGUE_ROUTES.rapanaio, DIALOGUE_ROUTES.scutty].contains(&context.2.as_str()) {
            i32::from(state.quest_dialogue.topic(&context).number)
        } else if context.2 == super::isle_of_evil::BOAT {
            // The authored Isle dialogue owns the seven preceding confirmations.
            i32::from(state.quest_dialogue.topic(&context).number)
        } else if context.2 == crate::durability::quest_state::carlos_trade::NPC
            && tracks.get(crate::durability::quest_state::carlos_trade::GREETING) == Some(&7)
        {
            7
        } else {
            previous.as_ref().map_or(0, |p| p.topic)
        },
        transition_key: String::new(),
    };
    // StorageTime is checked again at database transaction time before committing.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())?;
    let mut eligibility = if source
        .programs()
        .iter()
        .flat_map(|program| &program.document.rules)
        .filter(|rule| rule.npc == request.npc)
        .flat_map(|rule| &rule.guards)
        .any(|guard| {
            matches!(
                guard,
                oteryn_gameplay_quests::quest::npc_rules::NpcRuleGuard::Level { .. }
                    | oteryn_gameplay_quests::quest::npc_rules::NpcRuleGuard::Vocation { .. }
                    | oteryn_gameplay_quests::quest::npc_rules::NpcRuleGuard::Premium { .. }
            )
        }) {
        let facts = admission
            .states
            .spell_states
            .try_lock()
            .ok()?
            .get(runtime, actor, command.game_session_id)?
            .character_facts();
        let vocation = match facts.vocation {
            crate::spell::Vocation::None => "none",
            crate::spell::Vocation::Knight | crate::spell::Vocation::EliteKnight => "knight",
            crate::spell::Vocation::Paladin | crate::spell::Vocation::RoyalPaladin => "paladin",
            crate::spell::Vocation::Sorcerer | crate::spell::Vocation::MasterSorcerer => "sorcerer",
            crate::spell::Vocation::Druid | crate::spell::Vocation::ElderDruid => "druid",
            crate::spell::Vocation::Monk | crate::spell::Vocation::ExaltedMonk => "monk",
        };
        npc_program::NpcEligibility {
            level: facts.level,
            vocation: format!("oteryn:vocation.{vocation}"),
            completed_areas: None,
            premium_current: admission
                .session_account(command.game_session_id)
                .zip(admission.premium_coordinator)
                .is_some_and(|(account, owner)| {
                    owner.view(account).premium_gate().premium_current()
                }),
        }
    } else {
        npc_program::NpcEligibility::default()
    };
    eligibility.completed_areas = discovery
        .filter(|(character, _)| {
            Some(*character) == command.item_fence.map(|fence| fence.character_id)
        })
        .map(|(_, areas)| areas);
    let Some(appearance) = appearance else {
        return Some(Step::Refused);
    };
    let needs_inventory = npc_program::requires_current_inventory(&request, &source);
    let inventory = if needs_inventory {
        let Some(snapshot) =
            inventory.and_then(|snapshot| snapshot.for_fence(&request.npc, command.item_fence?))
        else {
            // A failed or stale read cannot be replaced by optimistic counts,
            // nor may it fall through to a speculative reply/topic.
            return Some(Step::Refused);
        };
        Some(snapshot)
    } else {
        None
    };
    let teleport = npc_program::teleport::preview_teleport_with_inventory(
        &request,
        &tracks,
        catalogue,
        now,
        &eligibility,
        inventory,
    )
    .ok()
    .flatten();
    if teleport.as_ref().is_some_and(|p| {
        ![
            DIALOGUE_ROUTES.in_service_of_yalahar_quest,
            DIALOGUE_ROUTES.the_ape_city_quest,
            oteryn_gameplay_quests::quest::isle_of_evil::QUEST,
            DIALOGUE_ROUTES.the_hunt_for_the_sea_serpent,
            DIALOGUE_ROUTES.the_paradox_tower_quest,
            DIALOGUE_ROUTES.wrath_of_the_emperor_quest,
            oteryn_gameplay_quests::quest::npc_rules::teleport::ANNUAL_AUTUMN_VINTAGE,
        ]
        .contains(&p.source.quest.as_str())
    }) {
        return Some(Step::Refused);
    }
    let plan = match teleport
        .as_ref()
        .map(|p| Ok(Some(p.source.clone())))
        .unwrap_or_else(|| {
            if let Some(inventory) = inventory {
                npc_program::preview_with_inventory(
                    &request,
                    &tracks,
                    catalogue,
                    now,
                    &eligibility,
                    player_name.as_deref(),
                    (&appearance.0, appearance.1),
                    inventory,
                )
            } else {
                npc_program::preview_with_appearance(
                    &request,
                    &tracks,
                    catalogue,
                    now,
                    &eligibility,
                    player_name.as_deref(),
                    (&appearance.0, appearance.1),
                )
            }
        }) {
        Ok(Some(plan)) => plan,
        Ok(None) => {
            if greeting {
                state.catalogue = None;
            }
            return None;
        }
        Err(_) => return Some(Step::Refused),
    };
    let next = Conversation {
        context: context.clone(),
        actor,
        npc: intent.npc_actor,
        npc_actor: admission.states.chat.engaged(command.game_session_id)?,
        topic: plan.next_topic,
    };
    let has_track_mutation = super::catalogue_track_mutation::has_mutation(&plan);
    if !has_track_mutation
        && !plan.completes
        && plan.effects.iter().any(|effect| {
            matches!(
                effect,
                NpcRuleEffect::Experience { .. }
                    | NpcRuleEffect::Outfit { .. }
                    | NpcRuleEffect::OutfitAddon { .. }
            )
        })
    {
        return Some(Step::Refused);
    }
    let supersedes_topic = plan.effects.iter().any(|effect| {
        matches!(
            effect,
            NpcRuleEffect::SetTopic { .. } | NpcRuleEffect::EndConversation { .. }
        )
    });
    if teleport.is_none() && !has_track_mutation && !plan.completes && !needs_inventory {
        let end = plan
            .effects
            .iter()
            .any(|effect| matches!(effect, NpcRuleEffect::EndConversation { .. }));
        let end_delay_ms = plan
            .effects
            .iter()
            .filter_map(|effect| match effect {
                NpcRuleEffect::EndConversation { delay_ms } => Some(*delay_ms),
                _ => None,
            })
            .min()
            .unwrap_or(0);
        if plan.reply.is_empty() && !end && !supersedes_topic {
            // An unhandled silent plan keeps the existing fallback; selected topic
            // changes still publish through the owner-transfer critical section.
            state.catalogue = Some(Pending::Topic(next));
            return None;
        }
        return Some(Step::Reply(Box::new(ReplyStep {
            lines: plan.reply,
            end,
            end_delay_ms,
            previous,
            next,
            supersedes_topic,
        })));
    }
    let damage = plan.effects.iter().find_map(|effect| match effect {
        NpcRuleEffect::DamagePlayer {
            amount,
            tutorial_hint,
        } => Some((*amount, *tutorial_hint)),
        _ => None,
    });
    let damage = match damage {
        Some((amount, tutorial_hint)) => Some(DialogueDamage {
            amount,
            tutorial_hint,
            fence: command.item_fence?,
        }),
        None => None,
    };
    request.transition_key = plan.selected_rule_keys.first()?.clone();
    let fallback_lines = if greeting && plan.reply.is_empty() {
        ordinary
            .conversation
            .as_ref()
            .map(|conversation| conversation.lines.clone())
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    Some(Step::Commit(Box::new(CommitStep {
        context,
        previous,
        next,
        request,
        fallback_lines,
        supersedes_topic,
        damage,
        magic: teleport.as_ref().map_or(0, |p| p.magic.len()),
        teleport: teleport.map(|p| p.destination),
    })))
}

fn response(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
    intent: &NpcTalkIntent,
    mut lines: Vec<String>,
) -> NpcTalkOutcome {
    if let Some(name) = admission.states.chat.speaker_name(session) {
        for line in &mut lines {
            *line = oteryn_gameplay_npc::quest_greetings::render_player_name(line, &name);
        }
    }
    NpcTalkOutcome {
        unknown: false,
        inventory_changed: false,
        disposition: NpcIntentDisposition::Ok,
        conversation: Some(NpcConversation {
            open: Some((intent.npc_actor, NpcConversationState::Open)),
            lines,
        }),
        window: None,
    }
}
fn end_response(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
    npc_actor: ExactActorRef,
    delay_ms: u64,
    response: &mut NpcTalkOutcome,
) {
    if delay_ms != 0 {
        let Some(generation) = admission.states.chat.npc_conversation_generation(session) else {
            return;
        };
        if let Ok(mut sessions) = admission.states.npc_conversations.sessions.lock()
            && let Some(state) = sessions.get_mut(&session)
        {
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(delay_ms);
            if state.delayed_end.as_ref().is_none_or(|end| {
                end.generation != generation
                    || end.npc_actor != npc_actor
                    || deadline < end.deadline
            }) {
                state.delayed_end = Some(DelayedEnd {
                    npc_actor,
                    generation,
                    deadline,
                });
            }
        }
        return;
    }
    admission.states.chat.end_engagement(session, npc_actor);
    if let Some(conversation) = &mut response.conversation {
        conversation.open = None;
    }
}

fn install(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
    next: Option<Conversation>,
) {
    if let Ok(mut sessions) = admission.states.npc_conversations.sessions.lock()
        && let Some(state) = sessions.get_mut(&session)
    {
        state.catalogue = next.map(Pending::Topic);
    }
}

pub(super) fn retire_for_quest_dialogue(state: &mut SessionNpc, context: &Context) {
    if matches!(&state.catalogue, Some(Pending::Topic(topic)) if &topic.context == context) {
        state.catalogue = None;
    }
}

fn install_success(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    command: UseCommand,
    context: &Context,
    next: Option<Conversation>,
    supersedes_topic: bool,
) -> bool {
    let Ok(mut sessions) = admission.states.npc_conversations.sessions.lock() else {
        return false;
    };
    let Some(state) = sessions.get_mut(&command.game_session_id) else {
        return false;
    };
    let matches = matches!(&state.catalogue, Some(Pending::Commit { request, next, .. })
        if request.command.game_session_id() == command.game_session_id
            && request.command.command_id().get() == command.command_id
            && &next.context == context);
    if !matches || state.quest_dialogue.has_pending_value() {
        return false;
    }
    if supersedes_topic && !state.quest_dialogue.retire_for_source(context) {
        return false;
    }
    state.catalogue = next.map(Pending::Topic);
    true
}

// Consume the exact pending dialogue before applying its live effect. Both
// fresh completion and receipt reconciliation share this publication path.
async fn publish_success(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    command: UseCommand,
    next: &Conversation,
    topic: Option<Conversation>,
    supersedes_topic: bool,
    damage: Option<DialogueDamage>,
) -> bool {
    let install = || install_success(admission, command, &next.context, topic, supersedes_topic);
    let Some(damage) = damage else {
        return install();
    };
    let session = command.game_session_id;
    // The programme is committed. An owner in use is waited for: ending the session here
    // would answer a finished talk with an unknown outcome.
    let deadline = super::super::AdmissionRetryBudget::for_command(admission.root).deadline;
    let (runtime, mut states) = loop {
        let (runtime, states) = super::super::lock_runtime_and_spell_states(
            &admission.runtime,
            &admission.states.spell_states,
        )
        .await;
        if command.item_fence != Some(damage.fence)
            || !runtime
                .bound_attacker_lease(next.actor, session)
                .is_ok_and(|lease| {
                    lease.character_id().as_bytes() == damage.fence.character_id.as_bytes()
                        && lease.generation() == damage.fence.character_lease_generation
                })
        {
            return install();
        }
        if states.spell_idle(&runtime, next.actor, session) {
            break (runtime, states);
        }
        drop(states);
        drop(runtime);
        if tokio::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    };
    if !install() {
        return false;
    }
    if !states.is_dead(next.actor) && states.get(&runtime, next.actor, session).is_some() {
        states.apply_npc_dialogue_damage(&runtime, next.actor, session, damage.amount);
        if let Some(hint) = damage.tutorial_hint {
            admission.states.tutorial_sessions.notice(
                session,
                oteryn_protocol_oteryn::tutorial_notices::TutorialNotice::Hint(hint),
            );
        }
    }
    true
}

pub(super) async fn apply(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: NpcTalkIntent,
    step: Step,
) -> NpcTalkOutcome {
    let rejected = || NpcTalkOutcome::only(NpcIntentDisposition::Rejected);
    let unknown = || NpcTalkOutcome {
        unknown: true,
        ..rejected()
    };
    let CommitStep {
        context,
        previous,
        next,
        request,
        fallback_lines,
        teleport,
        magic,
        damage,
        supersedes_topic,
    } = match step {
        Step::Reply(step) => {
            let ReplyStep {
                lines,
                end,
                end_delay_ms,
                previous,
                next,
                supersedes_topic,
            } = *step;
            {
                let runtime = admission.runtime.lock().await;
                if next.actor != actor
                    || next.npc != intent.npc_actor
                    || admission.states.npc_conversations.current_npc(
                        &admission.states.chat,
                        &runtime,
                        actor,
                        command.game_session_id,
                        &intent,
                    ) != Some(next.context.clone())
                {
                    return rejected();
                }
                let Ok(mut sessions) = admission.states.npc_conversations.sessions.lock() else {
                    return rejected();
                };
                let Some(state) = sessions.get_mut(&command.game_session_id) else {
                    return rejected();
                };
                if state.quest_dialogue.has_pending_value()
                    || matches!(state.catalogue, Some(Pending::Commit { .. }))
                {
                    return unknown();
                }
                let current = match &state.catalogue {
                    Some(Pending::Topic(p)) => Some(p),
                    _ => None,
                };
                if current != previous.as_ref() {
                    return rejected();
                }
                if supersedes_topic && !state.quest_dialogue.retire_for_source(&next.context) {
                    return unknown();
                }
                // Retire and publish under the same current-NPC/session critical section.
                state.catalogue = (!end).then_some(Pending::Topic(next.clone()));
            }
            let mut response = response(admission, command.game_session_id, &intent, lines);
            if end {
                end_response(
                    admission,
                    command.game_session_id,
                    next.npc_actor,
                    end_delay_ms,
                    &mut response,
                );
            }
            return response;
        }
        Step::Refused => return rejected(),
        Step::Held => return unknown(),
        Step::Commit(c) => *c,
    };
    let (Some(item_fence), Some(catalogue)) =
        (command.item_fence, admission.quest_catalogue.as_ref())
    else {
        return rejected();
    };
    let membership = NpcRuleCatalog::runtime()
        .ok()
        .is_some_and(|source| source.needs_cyclopedia(&request.npc, &request.message))
        .then(|| admission.npc_cyclopedia_membership())
        .flatten();
    // Acquire the physical item lane before the revision cursor and SQL transaction.
    let item_permit = match admission.queued_spell_lane().await {
        Ok(permit) => permit,
        // Nothing of this command is pending yet, so a busy lane refuses it.
        Err(error) => {
            return super::NpcReadRefusal::Durability(error).reply(
                &intent,
                command,
                "catalogue_lane",
            );
        }
    };
    let mut slot = admission
        .revision_sequencer
        .acquire(item_fence.character_id)
        .await;
    let holder_budget = super::super::AdmissionRetryBudget::for_command(admission.root);
    let fence = match super::read_npc_quest_fence(admission, command, &holder_budget).await {
        Ok(fence) => fence,
        Err(error) => return error.reply(&intent, command, "catalogue_fence"),
    };
    if fence.item_fence() != item_fence {
        return rejected();
    }
    {
        let runtime = admission.runtime.lock().await;
        let Ok(states) = admission.states.spell_states.try_lock() else {
            return rejected();
        };
        if states.is_dead(actor)
            || (damage.is_some()
                && states
                    .get(&runtime, actor, command.game_session_id)
                    .is_none())
            || !states.spell_idle(&runtime, actor, command.game_session_id)
            || admission.states.npc_conversations.current_npc(
                &admission.states.chat,
                &runtime,
                actor,
                command.game_session_id,
                &intent,
            ) != Some(context)
            || !runtime
                .bound_attacker_lease(actor, command.game_session_id)
                .is_ok_and(|lease| {
                    lease.character_id().as_bytes() == fence.character_id.as_bytes()
                        && lease.generation() == fence.character_lease_generation
                })
        {
            return rejected();
        }
    }
    {
        let Ok(mut sessions) = admission.states.npc_conversations.sessions.lock() else {
            return rejected();
        };
        let Some(state) = sessions.get_mut(&command.game_session_id) else {
            return rejected();
        };
        if state.quest_dialogue.has_pending_value()
            || matches!(state.catalogue, Some(Pending::Commit { .. }))
        {
            return unknown();
        }
        let current = match &state.catalogue {
            Some(Pending::Topic(p)) => Some(p),
            _ => None,
        };
        if current != previous.as_ref()
            || (request.npc == super::isle_of_evil::BOAT
                && i32::from(state.quest_dialogue.topic(&next.context).number) != request.topic)
        {
            return rejected();
        }
        state.catalogue = Some(Pending::Commit {
            character: fence.character_id,
            request: request.clone(),
            intent: intent.clone(),
            next: Box::new(next.clone()),
            fallback_lines: fallback_lines.clone(),
            teleport: teleport.is_some(),
            damage,
            supersedes_topic,
        });
    }
    if let Some(destination) = teleport {
        let started = {
            let mut runtime = admission.runtime.lock().await;
            teleport::start(
                admission,
                actor,
                command,
                teleport::DepartureProof {
                    request,
                    catalogue: Arc::clone(catalogue),
                    intent,
                    context: next.context.clone(),
                    magic,
                },
                destination,
                &mut runtime,
            )
        };
        drop(slot);
        drop(item_permit);
        if started.is_none() {
            install(admission, command.game_session_id, None);
            return rejected();
        }
        return resume(admission, command, None)
            .await
            .unwrap_or_else(unknown);
    }
    let moves_items = (request.npc == DIALOGUE_ROUTES.pemaret
        && request.transition_key.ends_with("/deliver"))
        || request.npc == DIALOGUE_ROUTES.tereban
            && (request.transition_key.ends_with("-deliver")
                || request.transition_key.ends_with("/mission-complete"));
    let outcome = slot
        .commit_npc_program(
            admission.root,
            admission.character,
            admission.holder,
            &item_permit,
            fence,
            request,
            Arc::clone(catalogue),
            &super::super::item_ref_admission::NativeItemWeights(
                match admission
                    .active_generation
                    .and_then(|generation| generation.native_gameplay())
                {
                    Some(native) => native,
                    None => {
                        install(admission, command.game_session_id, None);
                        return rejected();
                    }
                },
            )
            .for_admission(admission)
            .with_cyclopedia(membership),
            &admission.premium_coordinator,
        )
        .await;
    drop(slot);
    drop(item_permit);
    match outcome {
        Ok(commit)
            if commit.read_only
                || matches!(
                    commit.transition,
                    QuestTransitionOutcome::Committed(_)
                        | QuestTransitionOutcome::AlreadyCommitted(_)
                ) =>
        {
            #[cfg(test)]
            if super::drops_quest_npc_ack(command) {
                return unknown();
            }
            if !commit.magic_effects.is_empty() {
                let runtime = admission.runtime.lock().await;
                if runtime
                    .bound_attacker_lease(actor, command.game_session_id)
                    .is_ok()
                    && let Ok(at) = runtime.read_actor_position(actor)
                    && let Some(map) = admission.bundle_map()
                {
                    let at = at.position();
                    if let (Ok(x), Ok(y), Some(floor)) = (
                        u16::try_from(at.x),
                        u16::try_from(at.y),
                        i8::try_from(at.floor).ok().and_then(i8::checked_neg),
                    ) {
                        for effect in &commit.magic_effects {
                            map.facts.emit_movement_effect(
                                crate::map::overlay::TilePos { x, y, floor },
                                *effect,
                            );
                        }
                    }
                }
            }
            if !publish_success(
                admission,
                command,
                &next,
                (!commit.end_conversation).then_some(Conversation {
                    topic: commit.next_topic,
                    ..next.clone()
                }),
                supersedes_topic,
                damage.filter(|_| !commit.read_only),
            )
            .await
            {
                return unknown();
            }
            admission
                .refresh_quest_session(command.game_session_id, false)
                .await;
            let mut response = response(
                admission,
                command.game_session_id,
                &intent,
                if commit.reply.is_empty() {
                    fallback_lines
                } else {
                    commit.reply
                },
            );
            response.inventory_changed =
                !commit.read_only && (commit.inventory_changed || moves_items);
            if commit.end_conversation {
                end_response(
                    admission,
                    command.game_session_id,
                    next.npc_actor,
                    commit.end_delay_ms,
                    &mut response,
                );
            }
            response
        }
        Err(crate::durability::character_progression::CharacterProgressionError::Unavailable(
            error,
        )) if error.is_holder_unavailable() => super::busy(
            admission,
            command,
            &intent,
            error,
            "catalogue_commit",
            |state| state.catalogue = previous.map(Pending::Topic),
        ),
        Err(crate::durability::character_progression::CharacterProgressionError::Unavailable(
            _,
        )) => unknown(),
        _ => {
            install(admission, command.game_session_id, None);
            rejected()
        }
    }
}

pub(in crate::gameplay_transport) async fn resume(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    command: UseCommand,
    lost_actor: Option<ExactActorRef>,
) -> Option<NpcTalkOutcome> {
    let pending = admission
        .states
        .npc_conversations
        .sessions
        .lock()
        .ok()?
        .get(&command.game_session_id)?
        .catalogue
        .clone()?;
    let Pending::Commit {
        character,
        request,
        intent,
        next,
        fallback_lines,
        teleport,
        damage,
        supersedes_topic,
    } = pending
    else {
        return None;
    };
    let next = *next;
    let original = request.command;
    if original
        != CommandRef::new(
            command.game_session_id,
            CommandId::new(command.command_id).ok()?,
        )
    {
        return None;
    }
    let quest_hold = admission
        .states
        .newhaven_travel
        .holds
        .lock()
        .ok()?
        .get(&command.game_session_id)
        .is_some_and(|held| {
            held.slot.is_held()
                && held.frozen.command == original
                && matches!(
                    held.route,
                    super::super::newhaven_travel::Departure::Quest(_)
                )
        });
    if quest_hold {
        if lost_actor.is_some() {
            // Control-loss reconciliation owns any outstanding placement.
            return Some(super::held_quest_npc());
        }
        if admission
            .reconcile_newhaven_travel(next.actor, command.game_session_id)
            .await
            .is_none()
        {
            return Some(super::held_quest_npc());
        }
    }
    let moves_items = (request.npc == DIALOGUE_ROUTES.pemaret
        && request.transition_key.ends_with("/deliver"))
        || request.npc == DIALOGUE_ROUTES.tereban
            && (request.transition_key.ends_with("-deliver")
                || request.transition_key.ends_with("/mission-complete"));
    let result = if lost_actor.is_some() {
        admission
            .root
            .reconcile_npc_program(admission.character, character, request)
            .await
    } else {
        // Only the receipt is missing, so a busy holder is waited for with its own window.
        super::super::with_fresh_command_window(async {
            super::super::AdmissionRetryBudget::for_command(admission.root)
                .retry_command_guard(async || {
                    npc_read_attempt(
                        admission
                            .root
                            .reconcile_npc_program(admission.character, character, request.clone())
                            .await,
                        progression_read_error,
                    )
                })
                .await
        })
        .await
        .unwrap_or_else(|error| {
            Err(
                crate::durability::character_progression::CharacterProgressionError::Unavailable(
                    error,
                ),
            )
        })
    };
    if let Some(actor) = lost_actor {
        let Ok(commit) = result else {
            return Some(super::held_quest_npc());
        };
        let runtime = super::lock_lost_quest_npc_after_read(admission).await;
        if !super::complete_lost_quest_npc(
            admission,
            &runtime,
            actor,
            command,
            original,
            super::QuestNpcRecovery::Catalogue,
            commit.is_some(),
        ) {
            return Some(super::held_quest_npc());
        }
        return Some(if let Some(commit) = commit {
            if let QuestTransitionOutcome::Committed(receipt)
            | QuestTransitionOutcome::AlreadyCommitted(receipt) = commit.transition
            {
                admission.recover_quest_progress_notice(command.game_session_id, &receipt);
            }
            NpcTalkOutcome::only(NpcIntentDisposition::Ok)
        } else {
            NpcTalkOutcome::only(NpcIntentDisposition::Rejected)
        });
    }
    Some(match result {
        Ok(Some(commit)) => {
            let engaged = !teleport
                || admission.states.chat.engaged(command.game_session_id) == Some(next.npc_actor);
            if !publish_success(
                admission,
                command,
                &next,
                (!commit.end_conversation && engaged).then_some(Conversation {
                    topic: commit.next_topic,
                    ..next.clone()
                }),
                supersedes_topic,
                damage.filter(|_| !commit.read_only),
            )
            .await
            {
                return Some(NpcTalkOutcome {
                    unknown: true,
                    ..NpcTalkOutcome::only(NpcIntentDisposition::Rejected)
                });
            }
            admission
                .refresh_quest_session(command.game_session_id, false)
                .await;
            let mut response = response(
                admission,
                command.game_session_id,
                &intent,
                if commit.reply.is_empty() {
                    fallback_lines
                } else {
                    commit.reply
                },
            );
            response.inventory_changed = commit.inventory_changed || moves_items;
            if commit.end_conversation || !engaged {
                end_response(
                    admission,
                    command.game_session_id,
                    next.npc_actor,
                    commit.end_delay_ms,
                    &mut response,
                );
            }
            response
        }
        Ok(None) => {
            install(admission, command.game_session_id, None);
            NpcTalkOutcome::only(NpcIntentDisposition::Rejected)
        }
        Err(_) => NpcTalkOutcome {
            unknown: true,
            ..NpcTalkOutcome::only(NpcIntentDisposition::Rejected)
        },
    })
}

#[derive(Clone)]
pub(super) struct DelayedEnd {
    npc_actor: ExactActorRef,
    generation: u64,
    deadline: std::time::Instant,
}

pub(super) fn follow_end(
    conversations: &NpcConversations,
    chat: &ChatRuntime,
    session: GameSessionId,
) {
    let generation = chat.npc_conversation_generation(session);
    let engaged = chat.engaged(session);
    let due = {
        let Ok(mut sessions) = conversations.sessions.lock() else {
            return;
        };
        let Some(state) = sessions.get_mut(&session) else {
            return;
        };
        let Some(end) = &state.delayed_end else {
            return;
        };
        if generation != Some(end.generation) || engaged != Some(end.npc_actor) {
            state.delayed_end = None;
            return;
        }
        if std::time::Instant::now() < end.deadline {
            return;
        }
        state.delayed_end.take()
    };
    if let Some(end) = due
        && chat.npc_conversation_generation(session) == Some(end.generation)
    {
        chat.end_engagement(session, end.npc_actor);
    }
}

// Test-only observation of the topic produced by the normal command path.
#[cfg(test)]
impl NpcConversations {
    pub(in crate::gameplay_transport) fn catalogue_topic_for_test(
        &self,
        session: GameSessionId,
    ) -> Option<i32> {
        match &self.sessions.lock().ok()?.get(&session)?.catalogue {
            Some(Pending::Topic(conversation)) => Some(conversation.topic),
            _ => None,
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct DialogueRoutes<'a> {
    gnomally: &'a str,
    rapanaio: &'a str,
    scutty: &'a str,
    in_service_of_yalahar_quest: &'a str,
    the_ape_city_quest: &'a str,
    the_hunt_for_the_sea_serpent: &'a str,
    the_paradox_tower_quest: &'a str,
    wrath_of_the_emperor_quest: &'a str,
    pemaret: &'a str,
    tereban: &'a str,
    renown_topic: i32,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static DIALOGUE_ROUTES: std::sync::LazyLock<DialogueRoutes<'static>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../content/npcs/catalogue-routing.json"
        ))
        .expect("invalid catalogue-routing content")
    });

#[test]
fn loads_dialogue_routes() {
    assert!(DIALOGUE_ROUTES.rapanaio != DIALOGUE_ROUTES.scutty);
}
