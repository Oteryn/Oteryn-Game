//! Content selects a bounded exchange; the shared quest transaction owns every effect.
use super::super::{ComposedFreshAdmission, connection::UseCommand};
use super::quest_dialogue::{self, Choice, Step, Topic};
use super::*;
use oteryn_gameplay_quests::quest::world_callbacks::Storage;
use oteryn_gameplay_quests::quest::{dark_trails::message_contains, reward_callbacks};
use serde::Deserialize;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod any_topic_tests;
pub(in crate::gameplay_transport) mod dice;
#[cfg(test)]
mod fixture_offers;
mod offer_match;
mod offer_topic;
mod offers;
mod selection_facts;
mod storkus;
pub(super) use selection_facts::needs_facts;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Opening<'a> {
    npc: &'a str,
    keyword: &'a str,
    authored: &'a str,
    source: Option<&'a str>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KeywordRule<'a> {
    #[serde(borrow)]
    words: Vec<&'a str>,
    prefix: Option<&'a str>,
    quest: Option<&'a str>,
    exclude: Option<&'a str>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RewardDialogue<'a> {
    mission_keyword: &'a str,
    sinatuki_keyword: &'a str,
    grave_report: &'a str,
    wayland: &'a str,
    storehouse_ready: &'a str,
    storehouse_acknowledgement: &'a str,
    storehouse_unavailable: &'a str,
    twenty_miles: &'a str,
    eroth_authored: &'a str,
    eroth_legacy: &'a str,
    eroth_legacy_track: &'a str,
    cartography_map: &'a str,
    jorge: &'a str,
    storehouse_position: (u16, u16, i8),
    guardian_position: (u16, u16, i8),
    yeo_position: (u16, u16, i8),
    guardian: &'a str,
    yeo: &'a str,
    // Crystal ruprecht.lua:136-149, after the independent offer and exchange branches.
    ruprecht_story: Vec<&'a str>,
    openings: Vec<Opening<'a>>,
    reports: std::collections::BTreeMap<&'a str, Vec<&'a str>>,
    silver_exclusions: Vec<&'a str>,
    map_callbacks: Vec<&'a str>,
    first_quote: u16,
    last_quote: u16,
    yeo_topic: u16,
    story_track: &'a str,
    story_stages: [i64; 2],
    minzy_keywords: Vec<&'a str>,
    balance_reply: &'a str,
    amulet_started: i64,
    amulet_done: i64,
    amulet_seconds: i64,
    parcel_replies: Vec<&'a str>,
    outfit_topic: u16,
    addon_topics: [u16; 2],
    owned_outfit: &'a str,
    missing_outfit: &'a str,
    owned_addon: &'a str,
    eligible_hand_ins: Vec<&'a str>,
    storehouse_access: &'a str,
    cledwyn: &'a str,
    silver: &'a str,
    iriana: &'a str,
    rotem: &'a str,
    gnomally: &'a str,
    items: &'a str,
    ruprecht: &'a str,
    story_keyword: &'a str,
    travora_prefix: &'a str,
    passage: &'a str,
    eroth: &'a str,
    eroth_offer: &'a str,
    eroth_mission: &'a str,
    invalid_mission: &'a str,
    minzy: &'a str,
    kit_prompt: &'a str,
    amulet: &'a str,
    amulet_track: &'a str,
    amulet_timer: &'a str,
    amulet_owned: &'a str,
    ape_start: &'a str,
    ape_progress: &'a str,
    melchior: &'a str,
    appease_greeting: &'a str,
    marid_greeting: &'a str,
    tome_prefix: &'a str,
    roots_report: &'a str,
    trooper: &'a str,
    parcel_prefix: &'a str,
    missing_parcel: &'a str,
    parcel_progress: &'a str,
    gnommander: &'a str,
    low_level: &'a str,
    restart_pursuit: &'a str,
    statue_talk: &'a str,
    dedoras: &'a str,
    battle_mage: &'a str,
    steel: &'a str,
    amount_topic: u16,
    present_topic: u16,
    storehouse_topic: u16,
    cave_topic: u16,
    report_topic: u16,
    menu_words: std::collections::BTreeMap<&'a str, Vec<&'a str>>,
    crystal_callbacks: Vec<&'a str>,
    donor_keywords: std::collections::BTreeMap<&'a str, KeywordRule<'a>>,
    skjaar: &'a str,
    quiz_keyword: &'a str,
    spike: &'a str,
    hunting_tokens: &'a str,
    souvenir: &'a str,
    friends_track: &'a str,
    purchase_topics: [u16; 2],
    friends_first: i64,
    friends_last: i64,
    wait_reply: &'a str,
    range_reply: &'a str,
    minimum_reply: &'a str,
}

// Malformed embedded content is a build defect.
#[allow(clippy::expect_used)]
static DIALOGUE: std::sync::LazyLock<RewardDialogue<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/reward-dialogue.json"
    ))
    .expect("invalid embedded reward-dialogue")
});

#[test]
fn loads_reward_dialogue() {
    assert!(
        DIALOGUE
            .openings
            .iter()
            .all(|opening| !opening.authored.is_empty())
            && !DIALOGUE.parcel_replies.is_empty()
            && !DIALOGUE.ruprecht_story.is_empty()
    );
}

pub fn validate_quest_reward_offers() -> bool {
    offers::embedded().is_some()
        && !DIALOGUE.openings.is_empty()
        && DIALOGUE.first_quote <= DIALOGUE.last_quote
        && DIALOGUE.friends_first <= DIALOGUE.friends_last
        && DIALOGUE.amulet_seconds > 0
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Offers {
    schema: u32,
    offers: Vec<Offer>,
}
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct OfferCooldown {
    track: String,
    seconds: u32,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Offer {
    npc: String,
    #[serde(default)]
    shared_with: Option<String>,
    #[serde(default)]
    shared_travora_ticket_dialogue: bool,
    keywords: Vec<String>,
    #[serde(default)]
    msg_contains: bool,
    #[serde(default)]
    exclude_keywords: Vec<String>,
    topic: u16,
    #[serde(default)]
    any_topic: bool,
    #[serde(default)]
    crystal_keyword: bool,
    #[serde(default)]
    exclude_topic: Option<u16>,
    #[serde(default)]
    preserve_topic: bool,
    #[serde(default)]
    open_shop: bool,
    #[serde(default)]
    source_dialogue: bool,
    #[serde(default)]
    reward_order: Option<RewardOrder>,
    #[serde(default)]
    cooldown: Option<OfferCooldown>,
    next_topic: u16,
    #[serde(default)]
    weekday: Option<reward_callbacks::RewardWeekday>,
    // A dialogue alias can select the NPC's existing fenced reward callback.
    #[serde(default)]
    transition: Option<String>,
    storage: Vec<Storage>,
    #[serde(default)]
    requires: Vec<reward_callbacks::TrackRequirement>,
    #[serde(default)]
    inventory: Vec<reward_callbacks::InventoryRequirement>,
    reply: Vec<String>,
    #[serde(default)]
    minimum_level: Option<u32>,
    #[serde(default, alias = "premium")]
    requires_premium: Option<bool>,
    #[serde(default)]
    elapsed_at_least: Option<ElapsedRequirement>,
    #[serde(default)]
    maximum_level: Option<u32>,
    #[serde(default)]
    failure_reply: Vec<String>,
    #[serde(default)]
    failure_topic: Option<u16>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct ElapsedRequirement {
    track: String,
    seconds: u32,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum RewardOrder {
    Before,
    Alongside,
}

impl Offer {
    fn choice(&self) -> Choice {
        Choice {
            transition: None,
            next_topic: (!self.preserve_topic).then(|| Topic::from(self.next_topic)),
            reply: self.reply.clone(),
        }
    }
}

#[cfg(test)]
impl NpcConversations {
    pub(in crate::gameplay_transport) fn fixture_reward_callbacks(
        &self,
        rows: Vec<reward_callbacks::RewardCallback>,
    ) -> Result<(), String> {
        self.fixture_callback_rows
            .set(rows)
            .map_err(|_| "reward callback fixture already installed".to_owned())
    }
}

fn storehouse_available(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
    npc: EntityRef,
) -> Option<()> {
    use crate::foundation::MovementLocalPosition;
    use crate::map::{
        floor,
        overlay::TilePos,
        view::{MapFacts, placement_key},
    };

    if !service_context::at_placement(runtime, actor, session, npc, DIALOGUE.storehouse_position) {
        return None;
    }
    let map = admission.bundle_map()?;
    let callback = admission
        .callback_content()
        .iter()
        .find(|callback| callback.key == DIALOGUE.storehouse_access)?;
    let source = callback.selector.position?;
    let base = map.overlay.base().tile(source.x, source.y, source.floor)?;
    let ordinal = u8::try_from(callback.selector.ordinal?).ok()?;
    let key = placement_key(
        TilePos {
            x: source.x,
            y: source.y,
            floor: source.floor,
        },
        ordinal,
    )?;
    base.depths()
        .iter()
        .filter(|depth| **depth == 0)
        .nth(usize::from(ordinal))?;
    if map.facts.base_hidden(key) || !super::super::quest_callbacks::matches(map, callback, key) {
        return None;
    }
    let destination = callback.teleport?;
    let expected = runtime.read_actor_position(actor).ok()?;
    let pz_blocked = {
        let states = admission.states.spell_states.try_lock().ok()?;
        super::super::pvp_live::pz_blocked(&states, actor, session, admission.owner_now())
    };
    let doors = floor::BundleDoors(&map.facts);
    for position in [source, destination] {
        floor::prepare_quest_callback_teleport(
            runtime,
            admission.movement_cells(),
            actor,
            session,
            expected,
            MovementLocalPosition {
                x: i32::from(position.x),
                y: i32::from(position.y),
                floor: -i16::from(position.floor),
            },
            pz_blocked,
            &doors,
        )
        .ok()?;
    }
    Some(())
}

fn twenty_miles_placement(
    npc: &str,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
    named: EntityRef,
) -> bool {
    let at = if npc == DIALOGUE.guardian {
        DIALOGUE.guardian_position
    } else if npc == DIALOGUE.yeo {
        DIALOGUE.yeo_position
    } else {
        return true;
    };
    service_context::at_placement(runtime, actor, session, named, at)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
    Rewards { skip_opening: Option<&'static str> },
    Offers,
}

pub(super) struct RewardObservation<'a> {
    pub(super) inventory: Option<&'a super::reward_facts::RewardFacts>,
    pub(super) quest_now: Option<i64>,
}

pub(super) fn cledwyn_silver_trade(npc: &str, text: &str) -> bool {
    use oteryn_gameplay_quests::quest::npc_rules::msg_contains;

    npc == DIALOGUE.cledwyn
        && msg_contains(text, DIALOGUE.silver)
        && !DIALOGUE
            .silver_exclusions
            .iter()
            .any(|word| msg_contains(text, word))
}

pub(super) fn alternate_opening(
    catalogue: &oteryn_gameplay_quests::quest::QuestStateCatalogue,
    npc: &str,
    text: &str,
) -> Option<&'static str> {
    use oteryn_gameplay_quests::quest::npc_rules::NpcRuleCatalog;

    let opening = DIALOGUE
        .openings
        .iter()
        .find(|row| row.npc == npc && row.keyword == text)?;
    let has_source = match opening.source {
        Some(key) => catalogue.transition(key).is_some(),
        None => NpcRuleCatalog::runtime()
            .and_then(|rules| rules.admitted_for_npc(npc, catalogue))
            .is_ok_and(|rules| rules.is_some()),
    };
    (has_source && catalogue.transition(opening.authored).is_some()).then_some(opening.authored)
}

pub(super) async fn prefer_source_start(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
) -> bool {
    match (
        admission.session_account(session),
        admission.premium_coordinator,
    ) {
        (None, _) => true,
        (Some(account), Some(owner)) => !owner.premium_gate(account).await.premium_current(),
        (Some(_), None) => false,
    }
}

pub(in crate::gameplay_transport) fn iriana_npc() -> &'static str {
    DIALOGUE.iriana
}

/// Complete a greeting accepted by local chat using the addressed dialogue writer.
pub(in crate::gameplay_transport) async fn local_iriana_greeting(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
    command_id: u64,
    joined: u64,
    intent: NpcTalkIntent,
) -> Result<Option<Vec<String>>, ()> {
    let mut command = UseCommand {
        game_session_id: session,
        command_id,
        item_fence: None,
    };
    let step = {
        let runtime = admission.runtime.lock().await;
        let conversations = &admission.states.npc_conversations;
        let context = conversations
            .current_npc(&admission.states.chat, &runtime, actor, session, &intent)
            .ok_or(())?;
        if context.1 != joined || context.2 != DIALOGUE.iriana {
            return Err(());
        }
        // A local greeting can be the session's first NPC interaction.
        conversations
            .sessions
            .lock()
            .map_err(|_| ())?
            .entry(session)
            .or_default();
        prepare(
            admission,
            actor,
            command,
            &intent,
            &runtime,
            RewardObservation {
                inventory: None,
                quest_now: None,
            },
            Phase::Rewards { skip_opening: None },
        )
    };
    let Some(mut step) = step else {
        return Ok(None);
    };
    step.local_chat = true;
    command.item_fence = Some(
        admission
            .current_quest_fence(session)
            .await?
            .ok_or(())?
            .item_fence(),
    );
    let outcome = quest_dialogue::apply(admission, actor, command, intent, step).await;
    if outcome.unknown || outcome.disposition != NpcIntentDisposition::Ok {
        return Err(());
    }
    Ok(Some(
        outcome
            .conversation
            .map_or_else(Vec::new, |reply| reply.lines),
    ))
}

pub(super) fn needs_quest_clock(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    command: UseCommand,
    npc: &str,
    message: &str,
) -> bool {
    let text = callback_keyword(admission, command, npc, message);
    offers::load(admission).is_some_and(|offers| {
        offers.iter().any(|offer| {
            offer.elapsed_at_least.is_some()
                && offer.matches_npc(npc)
                && offer.matches_keyword(&text)
        })
    })
}

fn cartography_map_admitted(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &ChannelRuntimeV1,
) -> bool {
    use crate::content::native_gameplay::NativeItemDestination;

    const REVISION: &str = "definition-r1";
    let generation = admission.active_generation;
    super::super::item_ref_admission::pinned_index(runtime, generation)
        .and_then(|index| index.definition_ref("Item", DIALOGUE.cartography_map, REVISION))
        .is_some()
        && generation
            .and_then(|active| active.native_gameplay())
            .and_then(|native| native.item_policy(DIALOGUE.cartography_map, REVISION))
            .is_some_and(|policy| {
                let admission = &policy.record().admission;
                admission.materializable
                    && admission
                        .legal_destinations
                        .contains(&NativeItemDestination::CharacterInventory)
            })
}

pub(super) fn prepare(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: &NpcTalkIntent,
    runtime: &ChannelRuntimeV1,
    observation: RewardObservation<'_>,
    phase: Phase,
) -> Option<Step> {
    let RewardObservation {
        inventory,
        quest_now,
    } = observation;
    let catalogue = admission.quest_catalogue.as_deref()?;
    let callbacks = reward_callbacks::offered_rows(catalogue).ok()?;
    #[cfg(test)]
    let callbacks = admission
        .states
        .npc_conversations
        .fixture_callback_rows
        .get()
        .map_or(callbacks, |rows| rows.iter().collect());
    let offers = offers::load(admission)?;
    let context = admission.states.npc_conversations.current_npc(
        &admission.states.chat,
        runtime,
        actor,
        command.game_session_id,
        intent,
    )?;
    use oteryn_gameplay_entities::rashid_schedule::{
        RASHID_NPC_KEY, server_save_weekday_index, trade_available,
    };

    // Resolve sex-specific replies before testing for ambiguity. The writer
    // independently verifies the character's creation sex under its lock.
    let female = admission
        .states
        .chat
        .female_npc_speaker(command.game_session_id);
    let scheduled_now = if context.2 == RASHID_NPC_KEY {
        admission
            .states
            .npc_conversations
            .schedule_now()
            .filter(|&now| {
                runtime.visible_players_and_npcs().npcs.iter().any(|npc| {
                    npc.actor.placement_identity() == intent.npc_actor.identity
                        && npc.generation == intent.npc_actor.generation
                        && trade_available(RASHID_NPC_KEY, npc.position, now)
                })
            })
    } else {
        None
    };
    let available = |weekday: Option<reward_callbacks::RewardWeekday>| {
        weekday.is_none_or(|day| {
            scheduled_now.is_some_and(|now| day.monday_index() == server_save_weekday_index(now))
        })
    };
    let cartography_map_available =
        context.2 != DIALOGUE.rotem || cartography_map_admitted(admission, runtime);
    let placement = twenty_miles_placement(
        &context.2,
        runtime,
        actor,
        command.game_session_id,
        intent.npc_actor,
    );
    // The authored Spike offers and hand-ins share a topic. Let them handle
    // matching commission dialogue before the older NPC rule programme.
    let report_names = DIALOGUE.reports.get(context.2.as_str());
    let spike_commission = report_names.is_some();
    let text = callback_keyword(admission, command, &context.2, &intent.text);
    let raw_text = intent.text.trim().to_ascii_lowercase();
    let amount_prompt = context.2 == DIALOGUE.gnomally
        && admission
            .states
            .npc_conversations
            .sessions
            .lock()
            .ok()?
            .get(&command.game_session_id)
            .is_some_and(|state| {
                catalogue::awaiting_gnomally_amount(state, &context, actor, intent.npc_actor)
            });
    let offers = offers.iter().filter(|offer| {
        !(amount_prompt && offer.npc == context.2 && offer.keywords == [DIALOGUE.items])
    });
    let santa_story = context.2 == DIALOGUE.ruprecht
        && oteryn_gameplay_quests::quest::npc_rules::msg_contains(
            &raw_text,
            DIALOGUE.story_keyword,
        );
    let collection = &*storkus::DUST_COLLECTION;
    let requests_offer = if context.2 == collection.npc || context.2 == offer_topic::CYCLOPS {
        &text
    } else {
        &raw_text
    };
    let awaiting_amount = super::catalogue::awaiting_renown_amount(
        &admission.states.npc_conversations,
        command.game_session_id,
        &context,
    );
    let says_no = raw_text == "no";
    // A passage question replaces the ticket offer, even if travel later refuses.
    if matches!(phase, Phase::Rewards { .. })
        && admission
            .states
            .chat
            .npc_talk()
            .and_then(|book| book.get(&context.2))
            .is_some_and(|npc| {
                npc.travel_routes.iter().any(|route| {
                    raw_text == route.keyword || raw_text == route.route.key.replace('_', " ")
                })
            })
    {
        let mut sessions = admission.states.npc_conversations.sessions.lock().ok()?;
        let dialogue = &mut sessions.get_mut(&command.game_session_id)?.quest_dialogue;
        let topic = dialogue.topic(&context).number;
        if callbacks.iter().any(|callback| {
            callback.npc == context.2
                && callback.topic == topic
                && callback.key.starts_with(DIALOGUE.travora_prefix)
        }) {
            dialogue.retire_for_source(&context);
        }
    }
    if matches!(phase, Phase::Rewards { .. }) {
        offer_topic::retire_cyclops_offer(admission, command.game_session_id, &context, &text)?;
    }
    if says_no
        || (placement
            && !matches!(
                requests_offer.as_str(),
                "yes" | "hi" | "hello" | "bye" | "farewell"
            )
            && offers.clone().any(|offer| {
                offer.matches_npc(&context.2)
                    && available(offer.weekday)
                    && !(awaiting_amount && offer.next_topic == DIALOGUE.amount_topic)
                    && (phase == Phase::Offers || spike_commission || offer.reward_order.is_some())
                    && offer.matches_keyword(requests_offer)
            }))
    {
        let mut sessions = admission.states.npc_conversations.sessions.lock().ok()?;
        sessions
            .get_mut(&command.game_session_id)?
            .quest_dialogue
            .reward_request = (!says_no).then_some(context.clone());
    }
    let mut failure_reply = Vec::new();
    let mut failure_topic = None;
    let mut refused = false;
    let mut selected_fish = None;
    let mut open_shop = false;
    let mut clear_topic_on_refusal = false;
    let refusal_topic = |callback: &reward_callbacks::RewardCallback| {
        callback.clear_topic_on_refusal.then(Topic::default)
    };
    let callback_reply = |callback: &reward_callbacks::RewardCallback| {
        if callback.key == DIALOGUE.storehouse_ready {
            vec![
                DIALOGUE.storehouse_acknowledgement.into(),
                DIALOGUE.passage.into(),
            ]
        } else {
            callback.reply.clone()
        }
    };
    let mut append_story = santa_story;
    let step = quest_dialogue::prepare(
        admission,
        actor,
        command,
        intent,
        runtime,
        |context, topic, _, tracks| {
            // The present-bag confirmation returns before Ruprecht tells his story.
            if santa_story
                && topic.number == DIALOGUE.present_topic
                && oteryn_gameplay_quests::quest::npc_rules::msg_contains(&text, "yes")
            {
                append_story = false;
            }

            // Both Eroth programmes use the same NPC and confirmation topic.
            // New players start the authored journey; existing legacy saves
            // keep their route through the mirror and report.
            let eroth_uses_authored = (context.2 == DIALOGUE.eroth
                && catalogue.transition(DIALOGUE.eroth_offer).is_some())
            .then(|| {
                tracks
                    .get(DIALOGUE.eroth_legacy_track)
                    .is_none_or(|stage| *stage <= 0)
                    || tracks
                        .get(DIALOGUE.eroth_mission)
                        .is_some_and(|stage| *stage > 0)
            });
            let callbacks = callbacks
                .iter()
                .copied()
                .filter(|callback| {
                    cartography_map_available
                        || !DIALOGUE.map_callbacks.contains(&callback.key.as_str())
                })
                .filter(|callback| available(callback.weekday))
                .filter(|callback| {
                    callback.npc_area.as_ref().is_none_or(|area| {
                        super::service_context::npc_in_talk_range(
                            runtime,
                            actor,
                            command.game_session_id,
                            intent.npc_actor,
                        )
                        .is_some_and(|npc| {
                            area.contains(npc.position.x, npc.position.y, npc.position.floor)
                        })
                    })
                })
                .filter(|callback| match eroth_uses_authored {
                    Some(true) => !callback.key.starts_with(DIALOGUE.eroth_legacy),
                    Some(false) => !callback.key.starts_with(DIALOGUE.eroth_authored),
                    None => true,
                });
            // Crystal handles the report menu before commission requests.
            if topic.number == DIALOGUE.report_topic {
                let report_names = report_names.map(Vec::as_slice).unwrap_or_default();
                if !report_names.is_empty()
                    && offers.clone().any(|offer| {
                        offer.matches_npc(&context.2)
                            && offer.cooldown.is_some()
                            && offer.matches_keyword(&text)
                    })
                    && !report_names.iter().any(|name| crystal_keyword(&text, name))
                {
                    return Some(Choice {
                        transition: None,
                        next_topic: Some(Topic::from(0)),
                        reply: vec![DIALOGUE.invalid_mission.into()],
                    });
                }
            }
            let offers = offers
                .filter(|offer| available(offer.weekday))
                .filter(|offer| {
                    eroth_uses_authored != Some(true)
                        || !offer.matches_npc(&context.2)
                        || !offer
                            .storage
                            .iter()
                            .any(|gate| gate.track == DIALOGUE.eroth_legacy_track)
                });
            // The Cyclops keeps each metal quote on refusal. Apply a failure
            // topic where the source changes it, including skirt delivery.
            failure_topic = (text == "yes"
                && ((context.2 == offer_topic::CYCLOPS
                    && (DIALOGUE.first_quote..=DIALOGUE.last_quote).contains(&topic.number))
                    || (context.2 == DIALOGUE.yeo && topic.number == DIALOGUE.yeo_topic)))
                .then_some(0);
            let meets_level = |minimum: Option<u32>, maximum: Option<u32>| {
                (minimum.is_none() && maximum.is_none())
                    || inventory.is_some_and(|facts| {
                        (minimum.unwrap_or_default()..=maximum.unwrap_or(u32::MAX))
                            .contains(&facts.level)
                    })
            };
            let mut refusal = |lines: &[String], next_topic: Option<u16>| {
                refused = !lines.is_empty();
                (!lines.is_empty()).then(|| Choice {
                    transition: None,
                    next_topic: next_topic.map(Topic::from),
                    reply: lines.to_vec(),
                })
            };
            let track_value = |key: &str| {
                tracks
                    .get(key)
                    .copied()
                    .or_else(|| catalogue.track(key).map(|track| track.initial))
            };
            if context.2 == DIALOGUE.wayland
                && topic.number == DIALOGUE.storehouse_topic
                && (text == "yes"
                    || callbacks.clone().any(|callback| {
                        callback.key == DIALOGUE.storehouse_ready
                            && matches_reward_keyword(callback, &text)
                    }))
                && track_value(DIALOGUE.story_track)
                    .is_some_and(|stage| DIALOGUE.story_stages.contains(&stage))
                && storehouse_available(
                    admission,
                    runtime,
                    actor,
                    command.game_session_id,
                    intent.npc_actor,
                )
                .is_none()
            {
                return refusal(&[DIALOGUE.storehouse_unavailable.into()], Some(0));
            }
            let eligible = |storage: &[Storage]| {
                storage.iter().all(|s| {
                    track_value(&s.track)
                        .is_some_and(|value| (s.minimum..=s.maximum).contains(&value))
                })
            };
            if matches!(phase, Phase::Rewards { .. })
                && context.2 == DIALOGUE.minzy
                && catalogue
                    .track(oteryn_gameplay_quests::quest::bewitched::FAVOUR)
                    .is_some()
                && DIALOGUE.minzy_keywords.contains(&text.as_str())
            {
                let balance =
                    track_value(oteryn_gameplay_quests::quest::bewitched::FAVOUR).unwrap_or(0);
                return Some(Choice {
                    transition: None,
                    next_topic: None,
                    reply: vec![
                        DIALOGUE
                            .balance_reply
                            .replace("{balance}", &balance.to_string()),
                        DIALOGUE.kit_prompt.into(),
                    ],
                });
            }
            let account_matches = |offer: &Offer| {
                offer.requires_premium.is_none_or(|required| {
                    let premium = admission
                        .session_account(command.game_session_id)
                        .zip(admission.premium_coordinator)
                        .is_some_and(|(account, owner)| {
                            owner.view(account).premium_gate().premium_current()
                        });
                    premium == required
                })
            };
            let carried_matches = |offer: &Offer| {
                offer
                    .inventory
                    .iter()
                    .all(|rule| inventory.is_some_and(|facts| rule.holds(&facts.quantities)))
            };
            if let Phase::Rewards { skip_opening } = phase {
                let earlier = offers.clone().find(|offer| {
                    placement
                        && offer.reward_order.is_some()
                        && !(awaiting_amount && offer.next_topic == DIALOGUE.amount_topic)
                        && offer.admits(
                            &context.2,
                            topic.number,
                            &text,
                            catalogue,
                            tracks,
                            quest_now,
                        )
                        && carried_matches(offer)
                        && account_matches(offer)
                });
                if let Some(offer) = earlier {
                    if !meets_level(offer.minimum_level, offer.maximum_level) {
                        return refusal(
                            &offer.failure_reply,
                            offer.failure_topic.or(failure_topic),
                        );
                    }
                    if offer.source_dialogue {
                        return None;
                    }
                    if offer.reward_order == Some(RewardOrder::Before) {
                        open_shop = offer.open_shop;
                        return Some(offer.choice());
                    }
                }
                let amulet = context.2 == offer_topic::CYCLOPS && text == DIALOGUE.amulet;
                if amulet {
                    match track_value(DIALOGUE.amulet_track) {
                        Some(stage) if stage == DIALOGUE.amulet_started => {
                            let started = track_value(DIALOGUE.amulet_timer)?;
                            let remaining = started
                                .saturating_add(DIALOGUE.amulet_seconds)
                                .saturating_sub(crate::gameplay_transport::unix_seconds()?);
                            if remaining > 0 {
                                return refusal(&[offer_topic::waiting_reply(remaining)], None);
                            }
                        }
                        Some(stage) if stage == DIALOGUE.amulet_done => {
                            return refusal(&[DIALOGUE.amulet_owned.into()], Some(0));
                        }
                        _ => {}
                    }
                }
                let topic = if amulet
                    || text == DIALOGUE.mission_keyword
                        && context.2 == oteryn_gameplay_quests::quest::classic_talk::ROTTIN
                    || text == collection.mission && context.2 == collection.npc
                {
                    0
                } else {
                    topic.number
                };
                let mut choice = (|| {
                    let meets_requirements = |c: &reward_callbacks::RewardCallback| {
                        c.meets_track_requirements(catalogue, tracks)
                    };
                    let matching_stage = callbacks.clone().filter(|c| {
                        matches_reward_request(c, &context.2, topic, &text)
                            && matches_speaker(c, female)
                            && (c.quest != DIALOGUE.twenty_miles || placement)
                            && skip_opening != Some(c.key.as_str())
                            // Hairycles continues a saved source journey before
                            // offering the start of the separate authored route.
                            && !(c.key == DIALOGUE.ape_start
                                && tracks
                                    .get(DIALOGUE.ape_progress)
                                    .is_some_and(|stage| *stage > 0))
                            && eligible(&c.storage)
                            && c.state_ops
                                .iter()
                                .all(|op| op.advisory_holds(catalogue, tracks))
                            && c.participants.iter().all(|p| {
                                eligible(&p.storage)
                                    && p.state_ops
                                        .iter()
                                        .all(|op| op.advisory_holds(catalogue, tracks))
                            })
                            && (c.quest == DIALOGUE.twenty_miles || meets_requirements(c))
                    });
                    // Both programmes can teach Melchior's single greeting. The
                    // active Appease stage owns it when its transition is eligible.
                    let appease_greeting = context.2 == DIALOGUE.melchior
                        && matching_stage
                            .clone()
                            .any(|c| c.key == DIALOGUE.appease_greeting);
                    let matching_stage = matching_stage
                        .filter(|c| !appease_greeting || c.key != DIALOGUE.marid_greeting);
                    if let Some(result) = dice::select(command, matching_stage.clone()) {
                        let Ok(dice::Round {
                            callback,
                            player,
                            npc,
                        }) = result
                        else {
                            return refusal(&["Sorry, not possible.".into()], None);
                        };
                        if !meets_level(callback.minimum_level, callback.maximum_level)
                            || !callback.inventory.iter().all(|rule| {
                                inventory.is_some_and(|facts| rule.holds(&facts.quantities))
                            })
                        {
                            return refusal(&["Sorry, not possible.".into()], None);
                        }
                        failure_reply = callback.failure_reply.clone();
                        let player = player.to_string();
                        let npc = npc.to_string();
                        return Some(Choice {
                            transition: Some(callback.key.clone()),
                            next_topic: Some(Topic::from(callback.next_topic)),
                            reply: callback
                                .reply
                                .iter()
                                .map(|line| {
                                    line.replace("|PLAYER_ROLL|", &player)
                                        .replace("|NPC_ROLL|", &npc)
                                })
                                .collect(),
                        });
                    }
                    let mut selected = matching_stage.clone().filter(|c| {
                        (c.quest != DIALOGUE.twenty_miles || meets_requirements(c))
                            && c.inventory.iter().all(|rule| {
                                inventory.is_some_and(|facts| {
                                    if c.consumes_fish_stack() {
                                        facts
                                            .first_fish
                                            .as_ref()
                                            .is_some_and(|(_, stack)| rule.holds(stack))
                                    } else {
                                        rule.holds(&facts.quantities)
                                    }
                                })
                            })
                    });
                    if let Some(callback) = selected.next() {
                        if !callback.accepts_npc_match(selected.next().is_some()) {
                            return None;
                        }
                        if !meets_level(callback.minimum_level, callback.maximum_level)
                            && let Some(mut choice) = refusal(
                                &callback.failure_reply,
                                callback.failure_topic.or(failure_topic),
                            )
                        {
                            if choice.next_topic.is_none() {
                                choice.next_topic = refusal_topic(callback);
                            }
                            return Some(choice);
                        }
                        // Without a source refusal line, keep the exact selected
                        // transition: its locked owner must reject the level gate.
                        // Falling through would return the ordinary dialogue's Ok.
                        failure_reply = callback.failure_reply.clone();
                        clear_topic_on_refusal = callback.clear_topic_on_refusal;
                        failure_topic = callback.failure_topic.or(failure_topic);
                        if callback.consumes_fish_stack() {
                            selected_fish = Some(inventory?.first_fish.as_ref()?.0);
                        }
                        if callback.key.starts_with(DIALOGUE.tome_prefix)
                            || callback.key == DIALOGUE.roots_report
                        {
                            failure_topic = Some(0);
                        }
                        return Some(Choice {
                            transition: Some(callback.key.clone()),
                            next_topic: Some(Topic::from(callback.next_topic)),
                            reply: if callback.npc == DIALOGUE.trooper
                                && callback.key.starts_with(DIALOGUE.parcel_prefix)
                            {
                                failure_reply = vec![DIALOGUE.missing_parcel.into()];
                                failure_topic = Some(0);
                                let phase = track_value(DIALOGUE.parcel_progress)?;
                                let lines = &DIALOGUE.parcel_replies;
                                vec![
                                    lines
                                        .get(usize::try_from(phase.checked_sub(1)?).ok()?)?
                                        .to_string(),
                                ]
                            } else {
                                callback_reply(callback)
                            },
                        });
                    }
                    // Crystal storkus.lua:121-141 displays 20 minus the saved counter
                    // for an empty deposit and resets the topic.
                    if context.2 == collection.npc
                        && topic == collection.collection_topic
                        && let Some(saved) = track_value(collection.dust)
                        && let Some(facts) = inventory
                        && let Some(payment) = matching_stage
                            .clone()
                            .find_map(|callback| callback.take.first())
                        && facts.quantities.get(&payment.item).copied().unwrap_or(0) == 0
                    {
                        return Some(Choice {
                            transition: None,
                            next_topic: Some(Topic::from(0)),
                            reply: vec![reward_callbacks::storkus_dust_reply(0, saved)],
                        });
                    }
                    // A later stage with the same keyword cannot hide this stage's
                    // explicit refusal. Successful branches retain priority.
                    let mut blocked = matching_stage;
                    if let Some(callback) = blocked.next()
                        && callback.accepts_npc_match(blocked.next().is_some())
                        && let Some(mut choice) = refusal(
                            &callback.failure_reply,
                            callback.failure_topic.or(failure_topic),
                        )
                    {
                        if callback.key.starts_with(DIALOGUE.tome_prefix) {
                            choice.next_topic = Some(Topic::default());
                        } else if choice.next_topic.is_none() {
                            choice.next_topic = refusal_topic(callback);
                        }
                        return Some(choice);
                    }
                    None
                })();
                if let Some(offer) = earlier {
                    if let Some(choice) = &mut choice {
                        choice.reply.splice(..0, offer.reply.iter().cloned());
                        failure_reply.splice(..0, offer.reply.iter().cloned());
                    } else {
                        choice = Some(offer.choice());
                    }
                }
                if choice.is_some() || !spike_commission {
                    return choice;
                }
            }
            if context.2 == oteryn_gameplay_quests::quest::classic_talk::ROTTIN {
                return rottin_dialogue(topic, &text, tracks, |lines| refusal(lines, None));
            }
            if !placement {
                return None;
            }
            if let Some(offer) = offers.clone().find(|c| {
                c.reward_order.is_none()
                    && c.admits(
                        &context.2,
                        topic.number,
                        &text,
                        catalogue,
                        tracks,
                        quest_now,
                    )
                    && carried_matches(c)
                    && account_matches(c)
            }) {
                let cave_purchase =
                    offer.npc == DIALOGUE.gnommander && offer.topic == DIALOGUE.cave_topic;
                if let Some(cooldown) = &offer.cooldown {
                    let reported = track_value(&cooldown.track)?;
                    let now = crate::gameplay_transport::unix_seconds()?;
                    let remaining =
                        i64::from(cooldown.seconds).saturating_sub(now.saturating_sub(reported));
                    if remaining > 0 {
                        return refusal(
                            &[DIALOGUE
                                .wait_reply
                                .replace("{}", &(remaining - 1).to_string())],
                            None,
                        );
                    }
                }
                if !meets_level(offer.minimum_level, offer.maximum_level) {
                    if cave_purchase {
                        return refusal(&[DIALOGUE.low_level.into()], Some(0));
                    }
                    if offer.cooldown.is_some()
                        && let Some(level) = offer.minimum_level
                    {
                        let line = match offer.maximum_level {
                            Some(max) => DIALOGUE
                                .range_reply
                                .replace("{level}", &level.to_string())
                                .replace("{max}", &max.to_string()),
                            None => DIALOGUE
                                .minimum_reply
                                .replace("{level}", &level.to_string()),
                        };
                        return refusal(&[line], None);
                    }
                    return refusal(&offer.failure_reply, offer.failure_topic.or(failure_topic));
                }
                // An active commission refusal leaves any pending offer in place.
                if offer.cooldown.is_some() && offer.next_topic == 0 {
                    return refusal(&offer.reply, None);
                }
                if cave_purchase {
                    let owned = inventory?.cave_explorer_addons;
                    let reason = match (offer.next_topic, owned) {
                        (topic, Some(_)) if topic == DIALOGUE.outfit_topic => {
                            Some(DIALOGUE.owned_outfit)
                        }
                        (topic, None) if DIALOGUE.addon_topics.contains(&topic) => {
                            Some(DIALOGUE.missing_outfit)
                        }
                        (topic, Some(bits))
                            if topic == DIALOGUE.addon_topics[0] && bits & 1 != 0 =>
                        {
                            Some(DIALOGUE.owned_addon)
                        }
                        (topic, Some(bits))
                            if topic == DIALOGUE.addon_topics[1] && bits & 2 != 0 =>
                        {
                            Some(DIALOGUE.owned_addon)
                        }
                        _ => None,
                    };
                    if let Some(reason) = reason {
                        return refusal(&[reason.into()], Some(0));
                    }
                }
                if let Some(key) = &offer.transition {
                    // Keep the original callback, value plan and saved-definition pin.
                    callbacks.clone().find(|callback| {
                        callback.key == *key
                            && callback.npc == context.2
                            && callback.carried_item.is_none()
                            && callback.world_claim.is_none()
                    })?;
                    failure_reply = offer.failure_reply.clone();
                    failure_topic = offer.failure_topic.or(failure_topic);
                }
                let mut choice = offer.choice();
                choice.transition.clone_from(&offer.transition);
                if context.2 == collection.npc
                    && text == collection.mission
                    && offer.next_topic == collection.collection_topic
                {
                    choice.reply = storkus::collection_prompt(&offer.reply, inventory?);
                }
                return Some(choice);
            }
            if phase != Phase::Offers {
                return None;
            }
            // Earlier stages may share the terminal reward's keyword. Grizzly's
            // dedicated native dialogue and admitted programmes retain those stages;
            // the locked reward writer still proves every source predicate.
            if context.2 == oteryn_gameplay_quests::quest::grizzly_adams::NPC
                || oteryn_gameplay_quests::quest::npc_rules::NpcRuleCatalog::runtime()
                    .ok()
                    .and_then(|source| {
                        source
                            .admitted_for_npc(&context.2, catalogue)
                            .ok()
                            .flatten()
                    })
                    .is_some()
            {
                return None;
            }
            // A source-owned offer may explain why a mission prerequisite is
            // missing. Select an unambiguous stage before falling back to lore.
            let mut blocked = offers.filter(|offer| {
                offer.matches_npc(&context.2)
                    && offer.matches_topic(topic.number)
                    && offer.matches_keyword(&text)
                    && eligible(&offer.storage)
                    && carried_matches(offer)
                    && account_matches(offer)
                    && !offer.requires.iter().all(|r| r.holds(catalogue, tracks))
            });
            if let Some(offer) = blocked.next()
                && blocked.next().is_none()
                && let Some(choice) =
                    refusal(&offer.failure_reply, offer.failure_topic.or(failure_topic))
            {
                return Some(choice);
            }
            // A unique exchange owns its keyword even before eligibility.
            // Let the locked writer return the stage refusal, rather than falling
            // through to an unrelated legacy dialogue with the same text.
            let mut matching = callbacks.filter(|c| {
                matches_reward_request(c, &context.2, topic.number, &text)
                    && c.dice_outcome.is_none()
                    && c.greeting_encounter.is_empty()
                    // These Threatened Dreams NPCs also use "mission" to start
                    // their chapters. Claim that word only for an eligible hand-in.
                    && !DIALOGUE.eligible_hand_ins.contains(&c.key.as_str())
            });
            let mut callback = matching.next()?;
            // Iriana greets normally until a wrong bridge has actually lost the pursuit.
            if callback.key == DIALOGUE.restart_pursuit && !eligible(&callback.storage) {
                return None;
            }
            // Jack greets normally outside the statue stage, as the source does.
            if callback.key == DIALOGUE.statue_talk && !eligible(&callback.storage) {
                return None;
            }
            let other = matching.next();
            if !callback.accepts_npc_match(other.is_some()) {
                // Eroth uses "mission" both before accepting and for the terminal
                // report. When neither stage applies, the terminal source owns
                // the refusal, including on a new connection after completion.
                if let Some(other) = other
                    && context.2 == DIALOGUE.eroth
                    && callback.quest == other.quest
                    && matching.next().is_none()
                    && let Some(terminal) = [callback, other].into_iter().find(|c| c.completes)
                {
                    return refusal(
                        &terminal.failure_reply,
                        terminal.failure_topic.or(failure_topic),
                    );
                }
                // Dedoras has two branches per addon. If that addon's track
                // is spent, send the terminal branch to the locked owner for
                // a stage refusal, even after a fresh session has loaded it.
                if let Some(other) = other
                    && context.2 == DIALOGUE.dedoras
                    && callback.quest == DIALOGUE.battle_mage
                    && other.quest == callback.quest
                    && matching.next().is_none()
                    && !eligible(&callback.storage)
                    && !eligible(&other.storage)
                {
                    callback = [callback, other].into_iter().find(|c| c.completes)?;
                } else {
                    return None;
                }
            }
            if (!meets_level(callback.minimum_level, callback.maximum_level)
                || !callback
                    .inventory
                    .iter()
                    .all(|rule| inventory.is_some_and(|facts| rule.holds(&facts.quantities))))
                && let Some(mut choice) = refusal(
                    &callback.failure_reply,
                    callback.failure_topic.or(failure_topic),
                )
            {
                if choice.next_topic.is_none() {
                    choice.next_topic = refusal_topic(callback);
                }
                return Some(choice);
            }
            failure_reply = callback.failure_reply.clone();
            failure_topic = callback.failure_topic;
            clear_topic_on_refusal = callback.clear_topic_on_refusal;
            Some(Choice {
                transition: Some(callback.key.clone()),
                next_topic: Some(Topic::from(callback.next_topic)),
                reply: callback_reply(callback),
            })
        },
    );
    let step = step.or_else(|| {
        if !append_story || phase != Phase::Offers {
            return None;
        }
        quest_dialogue::prepare(admission, actor, command, intent, runtime, |_, _, _, _| {
            Some(Choice {
                transition: None,
                next_topic: None,
                reply: Vec::new(),
            })
        })
    });
    step.map(|mut step| {
        step.selected_fish = selected_fish;
        let mut step = step.with_failure_reply(failure_reply, failure_topic);
        if append_story {
            step.append_reply(&DIALOGUE.ruprecht_story);
        }
        step.with_refusal(refused)
            .with_quote_retirement(clear_topic_on_refusal)
            .with_shop_window(open_shop)
    })
}

#[cfg(test)]
#[test]
fn sterling_marker_offer_and_refusal_follow_the_source_topics() -> Result<(), serde_json::Error> {
    let offers: Offers = serde_json::from_str(include_str!(
        "../../../../../../content/quests/npc-offers/m16-targuna-marker.json"
    ))?;
    assert_eq!(offers.offers.len(), 2);
    let offer = &offers.offers[0];
    assert_eq!(offer.npc, "oteryn:npc.sterling");
    assert_eq!((offer.topic, offer.next_topic), (0, 2));
    assert!(
        offer.requires.is_empty(),
        "the mission question precedes the Morla check"
    );
    let refusal = &offers.offers[1];
    assert_eq!(refusal.npc, offer.npc);
    assert_eq!((refusal.topic, refusal.next_topic), (2, 0));
    assert!(
        refusal
            .storage
            .iter()
            .any(|r| r.track.ends_with("/morla_done")
                && r.minimum == 0
                && r.maximum == 0
                && r.preserve)
    );
    Ok(())
}

#[cfg(test)]
#[test]
fn q8_unnatural_selection_lazaran_offers_and_hands_in_the_skull() -> Result<(), String> {
    use std::collections::BTreeMap;

    const NPC: &str = "oteryn:npc.lazaran";
    const FRONTIER: &str = "oteryn:quest-progress/quest/u8_54/the_new_frontier/mission03";
    const QUESTLINE: &str = "oteryn:quest-progress/quest/u8_54/unnatural_selection/questline";
    const MISSION: &str = "oteryn:quest-progress/quest/u8_54/unnatural_selection/mission02";
    const SKULL: &str = "oteryn:item.tibia.i10159";

    let state = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("q8")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = state.catalogue();
    let offers = &offers::embedded().ok_or("registered quest offers")?.offers;
    let callbacks = reward_callbacks::offered_for(catalogue)?;
    let offer = |topic, text, tracks: &BTreeMap<String, i64>| {
        offers
            .iter()
            .find(|offer| offer.admits(NPC, topic, text, catalogue, tracks, None))
            .map(|offer| offer.next_topic)
    };
    let mut tracks = BTreeMap::from([(FRONTIER.into(), 2)]);
    assert_eq!(offer(12, "mission", &tracks), None);
    tracks.insert(FRONTIER.into(), 3);
    assert_eq!(offer(0, "please help", &tracks), Some(11));
    assert_eq!(offer(11, "yes", &tracks), Some(12));
    assert_eq!(offer(12, "mission", &tracks), Some(1));

    let hand_in = callbacks
        .iter()
        .find(|callback| {
            callback.npc == NPC && callback.topic == 4 && matches_reward_keyword(callback, "yes")
        })
        .ok_or("Lazaran's viewpoint hand-in")?;
    let [item] = hand_in.take.as_slice() else {
        return Err("expected one skull debit".into());
    };
    assert_eq!((item.item.as_str(), item.count), (SKULL, 1));
    tracks.insert(QUESTLINE.into(), 3);
    tracks.insert(MISSION.into(), 11);
    assert_eq!(offer(0, "mission", &tracks), Some(4));
    let transition = catalogue
        .transition(&hand_in.key)
        .ok_or("admitted hand-in")?;
    assert_eq!(
        catalogue.evaluate(transition, &tracks, 0),
        Err(oteryn_gameplay_quests::quest::QuestRefusal::StageMismatch)
    );
    tracks.insert(MISSION.into(), 12);
    let changes = catalogue
        .evaluate(transition, &tracks, 0)
        .map_err(|error| format!("{error:?}"))?;
    assert!(
        changes
            .iter()
            .any(|change| change.track == MISSION && change.after == 13)
    );
    let journal = oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&state)?;
    let mission = journal
        .content
        .active()
        .quests()
        .iter()
        .find(|quest| quest.key == hand_in.quest && quest.shown_in_quest_log)
        .and_then(|quest| {
            quest
                .missions
                .iter()
                .find(|mission| mission.track == MISSION)
        })
        .ok_or("All Around the World journal mission")?;
    assert_eq!((mission.start_value, mission.end_value), (1, 13));
    Ok(())
}

#[cfg(test)]
#[test]
fn cwdoor_key_dialogue_follows_native_offer_topics()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let offers = offers::embedded().ok_or("embedded quest reward offers")?;
    let state = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let tracks = std::collections::BTreeMap::new();
    for (npc, routes) in [
        (
            "oteryn:npc.a_prisoner",
            &[
                (0, "key", 0),
                (4, "riddle", 1),
                (1, "pd-d-ks-p-pd", 2),
                (3, "yes", 4),
                (4, "yes", 5),
            ][..],
        ),
        ("oteryn:npc.shirith", &[(1, "key", 1), (1, "a key", 1)]),
        (
            "oteryn:npc.skjaar",
            &[
                (6, "key", 1),
                (1, "yes", 2),
                (3, "redips", 4),
                (4, "7", 5),
                (4, "7 fingers", 5),
                (5, "black", 6),
                (0, "i need a key", 1),
                (1, "yes please", 2),
                (3, "his name was redips", 4),
                (4, "he had 7 fingers", 5),
                (5, "black demons", 6),
            ],
        ),
    ] {
        for &(topic, text, next) in routes {
            let choice = offers
                .offers
                .iter()
                .find(|offer| offer.admits(npc, topic, text, state.catalogue(), &tracks, None));
            assert_eq!(
                choice.map(|offer| offer.next_topic),
                Some(next),
                "{npc} {text}"
            );
        }
    }
    let callbacks = reward_callbacks::load()?;
    for key in [
        "oteryn:quest-reward/shirith-key-3033",
        "oteryn:quest-reward/skjaar-quiz-donation",
        "oteryn:quest-reward/skjaar-key-3142",
        "oteryn:quest-reward/l6-mad-mage-prisoner-apples",
        "oteryn:quest-reward/l6-mad-mage-prisoner-key",
    ] {
        let callback = callbacks.iter().find(|row| row.key == key).ok_or(key)?;
        assert!(matches_reward_keyword(callback, "yes please"), "{key}");
        assert!(!matches_reward_keyword(callback, "eyes"), "{key}");
    }
    let npc = "oteryn:npc.a_prisoner";
    let mut tracks = std::collections::BTreeMap::from([(
        "oteryn:quest-progress/l6/mad-mage/prisoner/payments".to_owned(),
        1,
    )]);
    for text in ["key", "riddle"] {
        let offer = offers
            .offers
            .iter()
            .find(|offer| offer.admits(npc, 0, text, state.catalogue(), &tracks, None));
        assert_eq!(offer.map(|offer| offer.next_topic), Some(3), "{text}");
    }
    tracks.insert("oteryn:quest-progress/l6/mad-mage/prisoner".to_owned(), 1);
    for text in ["key", "riddle"] {
        assert!(offers.offers.iter().all(|offer| {
            offer.next_topic == 0 || !offer.admits(npc, 0, text, state.catalogue(), &tracks, None)
        }));
    }
    let callbacks = reward_callbacks::load()?;
    for topic in [2, 6] {
        let callback = callbacks
            .iter()
            .find(|callback| callback.npc == "oteryn:npc.skjaar" && callback.topic == topic)
            .ok_or("Skjaar confirmation")?;
        assert!(matches_reward_keyword(callback, "oh yes please"));
        assert!(!matches_reward_keyword(callback, "eyes"));
        assert!(!matches_reward_keyword(callback, "yes i need a key"));
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn regional_hunt_dialogue_earlier_offers_admit_mixed_keywords() -> Result<(), String> {
    let loaded = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("hunt-offers")
        .map_err(|error| format!("{error:?}"))?;
    let offers: Offers = serde_json::from_str(include_str!(
        "../../../../../../content/quests/shared-reward-offers.json"
    ))
    .map_err(|error| error.to_string())?;
    let mut missed = Vec::new();
    for npc in ["oteryn:npc.lugri", "oteryn:npc.gabel", "oteryn:npc.malor"] {
        let mut matching = offers
            .offers
            .iter()
            .filter(|offer| offer.npc == npc && offer.topic == 0)
            .peekable();
        assert!(matching.peek().is_some(), "missing offers for {npc}");
        for offer in matching {
            let tracks = offer
                .storage
                .iter()
                .map(|s| (s.track.clone(), s.minimum))
                .chain(offer.requires.iter().map(|r| (r.track.clone(), r.minimum)))
                .collect();
            for keyword in &offer.keywords {
                let message = format!("{keyword} task");
                if !offer.admits(npc, 0, &message, loaded.catalogue(), &tracks, None) {
                    missed.push((npc, message));
                }
            }
        }
    }
    assert!(missed.is_empty(), "earlier offers missed: {missed:?}");
    Ok(())
}

// Crystal's zalamon.lua has no Premium check on the Children of the Revolution opening or on
// the Wrath of the Emperor opening and crate, so the native rows must not add one.
#[cfg(test)]
#[test]
fn zalamon_openings_have_no_premium_gate_like_the_donor() -> Result<(), String> {
    let callbacks = reward_callbacks::load()?;
    for key in [
        "oteryn:quest-reward/chosen/wrath/start",
        "oteryn:quest-reward/chosen/wrath/crate",
    ] {
        let row = callbacks.iter().find(|row| row.key == key).ok_or(key)?;
        assert!(!row.requires_premium, "{key}");
    }
    let offers = offers::embedded().ok_or("source offers")?;
    for (topic, next) in [(0, 1), (1, 2)] {
        let offer = offers
            .offers
            .iter()
            .find(|offer| {
                offer.npc == "oteryn:npc.zalamon"
                    && offer.topic == topic
                    && offer.next_topic == next
                    && offer
                        .requires
                        .iter()
                        .any(|r| r.track.ends_with("the_new_frontier/mission08"))
            })
            .ok_or("Children of the Revolution opening offer")?;
        assert_ne!(offer.requires_premium, Some(true), "topic {topic}");
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn supplies_offers_require_premium_and_wait_for_the_daily_reset() -> Result<(), String> {
    let loaded =
        oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("supplies-offers")
            .map_err(|error| format!("{error:?}"))?;
    let offers = offers::embedded().ok_or("embedded offers")?;
    let now = 1_000_000;
    let last_report = "oteryn:quest-progress/wrath-city/last-report";
    for npc in ["oteryn:npc.zalamon", "oteryn:npc.chartan"] {
        for topic in [41, 42, 43, 44] {
            let offer = offers
                .offers
                .iter()
                .find(|offer| offer.npc == npc && offer.next_topic == topic)
                .ok_or_else(|| format!("missing supplies topic {topic} for {npc}"))?;
            assert_eq!(offer.requires_premium, Some(true));
            if topic == 44 {
                let mut tracks = offer
                    .requires
                    .iter()
                    .map(|r| (r.track.clone(), r.minimum))
                    .collect::<std::collections::BTreeMap<_, _>>();
                tracks.insert(last_report.into(), now);
                assert!(!offer.admits(npc, 0, "supplies", loaded.catalogue(), &tracks, Some(now)));
                tracks.insert(last_report.into(), now - 86_399);
                assert!(!offer.admits(npc, 0, "supplies", loaded.catalogue(), &tracks, Some(now)));
                tracks.insert(last_report.into(), now - 86_400);
                assert!(offer.admits(npc, 0, "supplies", loaded.catalogue(), &tracks, Some(now)));
            }
        }
    }
    Ok(())
}

#[cfg(any(test, feature = "test-support"))]
pub(in crate::gameplay_transport) fn fixture_rafzan_resume(
    npc: &str,
    topic: u16,
    text: &str,
    catalogue: &oteryn_gameplay_quests::quest::QuestStateCatalogue,
    tracks: &std::collections::BTreeMap<String, i64>,
) -> Option<(u16, Vec<String>)> {
    let offers = offer_match::rafzan_offers()?;
    let offer = offers
        .offers
        .iter()
        .find(|o| o.admits(npc, topic, text, catalogue, tracks, None))?;
    Some((offer.next_topic, offer.reply.clone()))
}

/// A recognized reward confirmation may not fall through to ordinary dialogue
/// when every native quest owner declined it. Greeting words retain their owner.
pub(super) fn unhandled_confirmation(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: &NpcTalkIntent,
    runtime: &ChannelRuntimeV1,
    received_at: oteryn_simulation_determinism::SemanticTimeMicros,
) -> bool {
    let text = intent.text.trim().to_ascii_lowercase();
    if matches!(text.as_str(), "hi" | "hello" | "bye" | "farewell") {
        return false;
    }
    let Some(context) = admission.states.npc_conversations.current_npc(
        &admission.states.chat,
        runtime,
        actor,
        command.game_session_id,
        intent,
    ) else {
        return false;
    };
    let text = if context.2 == oteryn_gameplay_quests::quest::classic_talk::ROTTIN {
        text
    } else {
        callback_keyword(admission, command, &context.2, &intent.text)
    };
    if admission.has_pending_paid_confirmation(command, intent, &context, received_at) {
        return false;
    }
    let Ok(sessions) = admission.states.npc_conversations.sessions.lock() else {
        return true;
    };
    let Some(state) = sessions.get(&command.game_session_id) else {
        return false;
    };
    let topic = state.quest_dialogue.topic(&context).number;
    let requested = state.quest_dialogue.reward_request.as_ref() == Some(&context);
    drop(sessions);
    let Some(catalogue) = admission.quest_catalogue.as_deref() else {
        return false;
    };
    let placement = twenty_miles_placement(
        &context.2,
        runtime,
        actor,
        command.game_session_id,
        intent.npc_actor,
    );
    reward_callbacks::offered_rows(catalogue).is_ok_and(|callbacks| {
        callbacks.iter().any(|callback| {
            callback.npc == context.2
                && (callback.quest != DIALOGUE.twenty_miles || placement)
                && (callback.topic == topic
                    || requested
                    || (callback.npc == DIALOGUE.gnommander && crystal_keyword(&text, "yes"))
                    // The forge requires a specific offer before it accepts yes.
                    || callback.key == DIALOGUE.steel)
                && matches_reward_keyword(callback, &text)
        })
    })
}

/// Crystal MsgContains rejects a keyword if any occurrence follows a Lua %w byte.
pub(super) fn crystal_keyword(text: &str, word: &str) -> bool {
    let mut matches = text.match_indices(word);
    let allowed = |(index, _): (usize, &str)| {
        index == 0 || !text.as_bytes()[index - 1].is_ascii_alphanumeric()
    };
    matches.next().is_some_and(allowed) && matches.all(allowed)
}

fn matches_menu_or_exact_keyword(npc: &str, keywords: &[String], text: &str) -> bool {
    if npc == DIALOGUE.skjaar {
        // The key prompt can restart the quiz at any topic, including a paid confirmation.
        if crystal_keyword(text, DIALOGUE.quiz_keyword) {
            return keywords.iter().any(|word| word == DIALOGUE.quiz_keyword);
        }
        return keywords.iter().any(|word| crystal_keyword(text, word));
    }
    keywords.iter().any(|word| {
        word == text
            || (DIALOGUE
                .menu_words
                .get(npc)
                .is_some_and(|words| words.contains(&word.as_str()))
                && message_contains(text, word))
            || (npc == DIALOGUE.jorge && word == DIALOGUE.souvenir && message_contains(text, word))
    })
}

#[cfg(test)]
#[test]
fn toothless_tim_confirms_one_kiss_for_each_speaker() -> Result<(), String> {
    let state = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let rows = reward_callbacks::offered_rows(state.catalogue())?;
    for (female, suffix) in [(false, "tim-kiss-male"), (true, "tim-kiss-female")] {
        let mut matches = rows.iter().filter(|row| {
            matches_reward_request(row, "oteryn:npc.toothless_tim", 3482, "yes")
                && matches_speaker(row, female)
        });
        let answer = matches.next().ok_or("missing kiss confirmation")?;
        assert!(answer.accepts_npc_match(matches.next().is_some()));
        assert!(answer.key.ends_with(suffix));
        assert!(!answer.requires_actor_conditions.is_empty());
    }
    Ok(())
}

fn matches_speaker(callback: &reward_callbacks::RewardCallback, female: bool) -> bool {
    callback
        .creation_sex
        .is_none_or(|sex| female == (sex == reward_callbacks::CreationSex::Female))
}

fn matches_reward_request(
    callback: &reward_callbacks::RewardCallback,
    npc: &str,
    topic: u16,
    text: &str,
) -> bool {
    callback.carried_item.is_none()
        && callback.npc == npc
        && callback.topic == topic
        && matches_reward_keyword(callback, text)
}

fn matches_reward_keyword(callback: &reward_callbacks::RewardCallback, text: &str) -> bool {
    if DIALOGUE.crystal_callbacks.contains(&callback.key.as_str()) {
        return callback
            .keywords
            .iter()
            .any(|word| crystal_keyword(text, word));
    }
    if callback.npc == DIALOGUE.skjaar {
        return matches_menu_or_exact_keyword(&callback.npc, &callback.keywords, text);
    }
    if callback.quest == DIALOGUE.spike && DIALOGUE.reports.contains_key(callback.npc.as_str()) {
        return callback
            .keywords
            .iter()
            .any(|word| crystal_keyword(text, word));
    }
    if callback.keywords.iter().any(|word| {
        let donor_keyword = DIALOGUE
            .donor_keywords
            .get(callback.npc.as_str())
            .is_some_and(|rule| {
                rule.words.contains(&word.as_str())
                    && rule
                        .prefix
                        .is_none_or(|prefix| callback.key.starts_with(prefix))
                    && rule.quest.is_none_or(|quest| callback.quest == quest)
                    && rule.exclude != Some(text)
            });
        donor_keyword && crystal_keyword(text, word)
    }) {
        return true;
    }
    if callback.npc == DIALOGUE.trooper && callback.key.starts_with(DIALOGUE.parcel_prefix) {
        return callback
            .keywords
            .iter()
            .any(|word| message_contains(text, word));
    }
    if callback.npc == DIALOGUE.jorge
        && callback.quest == DIALOGUE.hunting_tokens
        && DIALOGUE.purchase_topics.contains(&callback.topic)
        && callback.give.is_some()
    {
        // Jorge opens the menu before checking item names, even at the purchase topic.
        return !message_contains(text, DIALOGUE.souvenir)
            && callback
                .keywords
                .iter()
                .any(|word| message_contains(text, word));
    }
    callback.matches_keyword(text)
        || (callback.npc == DIALOGUE.jorge
            && callback.exclude_keywords.is_empty()
            && matches_menu_or_exact_keyword(&callback.npc, &callback.keywords, text))
}

#[cfg(test)]
#[test]
fn donor_mission_and_root_keywords_match_in_speech() -> Result<(), String> {
    let callbacks = reward_callbacks::load()?;
    for (suffix, speech, unrelated) in [
        ("/native-roots-start", "i brought food", "seafood"),
        ("/native-roots-report-food", "yes please", "eyes"),
        ("/l2-cael-tome-1", "yes please", "eyes"),
        ("/l2-cael-tome-13", "yes please", "eyes"),
        ("/l12-cave-explorer-base", "yes please", "eyes"),
        ("/l2-alliance-start", "my mission", "permission"),
        ("/l2-zalamon-symbols", "yes please", "eyes"),
        ("/l2-zalamon-poison-report", "my mission", "wrath mission"),
    ] {
        let row = callbacks
            .iter()
            .find(|row| row.key.ends_with(suffix))
            .ok_or(suffix)?;
        assert!(matches_reward_keyword(row, speech), "{suffix}");
        assert!(!matches_reward_keyword(row, unrelated), "{suffix}");
    }
    let offers = offers::embedded().ok_or("source offers")?;
    for (npc, topic, next, speech, unrelated) in [
        ("oteryn:npc.zalamon", 0, 1, "my mission", "wrath mission"),
        ("oteryn:npc.zalamon", 1, 2, "yes please", "eyes"),
        ("oteryn:npc.cael", 0, 1, "i found a tome", "customer"),
        ("oteryn:npc.gnommander", 20, 22, "first addon", "headfirst"),
    ] {
        let offer = offers
            .offers
            .iter()
            .find(|o| o.npc == npc && o.topic == topic && o.next_topic == next)
            .ok_or(npc)?;
        assert!(offer.matches_keyword(speech));
        assert!(!offer.matches_keyword(unrelated));
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn fifth_outpost_accepts_a_delivery_sentence() -> Result<(), String> {
    let callbacks = reward_callbacks::load()?;
    let outpost = callbacks
        .iter()
        .find(|c| c.key.ends_with("l12-spike-parcel-32157-32521-15"))
        .ok_or("fifth outpost")?;
    assert!(matches_reward_keyword(
        outpost,
        "i have something to deliver"
    ));
    assert!(!matches_reward_keyword(outpost, "handsomething"));
    Ok(())
}

#[cfg(test)]
#[test]
fn q5_chondur_source_shaman_hand_ins_stay_held_until_counterspell_is_live() -> Result<(), String> {
    #[derive(Deserialize)]
    struct ShamanCallbacks {
        callbacks: Vec<reward_callbacks::RewardCallback>,
    }

    let state = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = state.catalogue();
    let ShamanCallbacks { callbacks } = serde_json::from_str(include_str!(
        "../../../../../../content/quests/npc-callbacks/shaman-outfits.json"
    ))
    .map_err(|error| error.to_string())?;
    let offers: Offers = serde_json::from_str(include_str!(
        "../../../../../../content/quests/npc-offers/shaman-outfits.json"
    ))
    .map_err(|error| error.to_string())?;
    let live_callbacks = reward_callbacks::offered_for(catalogue)?;
    assert_eq!(callbacks.len(), 4);
    for callback in &callbacks {
        assert!(
            catalogue.transition(&callback.key).is_none(),
            "{}",
            callback.key
        );
        assert!(!live_callbacks.iter().any(|row| row.key == callback.key));
    }
    let live_offers = offers::embedded().ok_or("embedded offers")?;
    let npc = "oteryn:npc.chondur";
    let stage = "oteryn:quest-progress/quest/u7_8/shaman_outfits/addon_staff_mask";
    assert!(!live_offers.offers.iter().any(|offer| {
        offer.matches_npc(npc) && offer.storage.iter().any(|gate| gate.track == stage)
    }));
    for (topic, step, prompt, addon, mission, expected) in [
        (5, 1, "mandrake", 2, "mission_staff", [(3002, 5), (5014, 1)]),
        (
            6,
            3,
            "banana staff",
            1,
            "mission_mask",
            [(3348, 5), (3403, 5)],
        ),
    ] {
        let mut candidates = callbacks
            .iter()
            .filter(|row| matches_reward_request(row, npc, topic, "yes"));
        let callback = candidates.next().ok_or("missing Chondur hand-in")?;
        assert!(candidates.next().is_none());
        let tracks = std::collections::BTreeMap::from([(stage.into(), step)]);
        assert!(offers.offers.iter().any(|offer| {
            offer.next_topic == topic && offer.admits(npc, 0, prompt, catalogue, &tracks, None)
        }));
        assert_eq!(callback.next_topic, 0);
        assert_eq!(
            callback
                .take
                .iter()
                .map(|item| (item.item.clone(), item.count))
                .collect::<Vec<_>>(),
            expected.map(|(item, count)| (format!("oteryn:item.tibia.i{item}"), count))
        );
        let outfit = callback.outfit.as_ref().ok_or("shaman addon grant")?;
        assert_eq!(outfit.outfit, "oteryn:outfit.shaman");
        assert_eq!(outfit.addons, addon);
        assert!(callback.addon_only);
        assert_eq!(callback.requires_outfits, ["oteryn:outfit.shaman"]);
        assert_eq!(
            callback.forbids_addons.as_slice(),
            std::slice::from_ref(outfit)
        );
        assert_eq!(
            callback.requires_addons.first().map(|outfit| outfit.addons),
            (topic == 6).then_some(2)
        );
        assert_eq!(
            callback.achievement.as_deref(),
            Some("oteryn:achievement/way_of_the_shaman")
        );
        assert_eq!(
            callback
                .magic_effects
                .iter()
                .map(|cue| cue.effect.as_str())
                .collect::<Vec<_>>(),
            ["CONST_ME_MAGIC_GREEN"]
        );
        let completion = callback
            .storage
            .iter()
            .find(|gate| gate.track.ends_with(mission))
            .ok_or("Shaman journal progress")?;
        assert_eq!(
            (completion.minimum, completion.maximum, completion.set),
            (1, 1, 2)
        );
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn jorge_matches_souvenir_and_all_replica_names_in_messages() -> Result<(), String> {
    let callbacks = reward_callbacks::load()?;
    let jorge = callbacks
        .iter()
        .filter(|callback| callback.npc == DIALOGUE.jorge);
    let menu = jorge
        .clone()
        .find(|callback| callback.key.ends_with("/questpc7-tokens-replica-rewards"))
        .ok_or("Jorge's initial menu")?;
    let repeat_menu = offers::embedded()
        .and_then(|document| {
            document
                .offers
                .iter()
                .find(|offer| offer.npc == DIALOGUE.jorge)
        })
        .ok_or("Jorge's repeat menu")?;
    let menu_message = "What souvenirs do you have?";
    assert!(matches_reward_keyword(menu, menu_message));
    assert!(repeat_menu.matches_keyword(menu_message));
    assert!(!matches_reward_keyword(menu, "xSouvenir souvenir"));
    assert!(!repeat_menu.matches_keyword("xSouvenir souvenir"));

    let exchanges = jorge.filter(|callback| callback.give.is_some());
    assert_eq!(
        exchanges
            .clone()
            .filter(|callback| callback.topic == 1)
            .count(),
        102
    );
    assert_eq!(
        exchanges
            .clone()
            .filter(|callback| callback.topic == 101)
            .count(),
        51
    );
    assert_eq!(exchanges.clone().count(), 153);
    for callback in exchanges {
        for word in &callback.keywords {
            assert!(
                matches_reward_keyword(
                    callback,
                    &format!("I'd like {}, please", word.to_ascii_uppercase())
                ),
                "{} must accept {word} in a message",
                callback.key
            );
            assert!(!matches_reward_keyword(callback, &format!("x{word}")));
            assert!(!matches_reward_keyword(
                callback,
                &format!("souvenir {word}")
            ));
        }
    }
    Ok(())
}

fn callback_keyword(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    command: UseCommand,
    npc: &str,
    text: &str,
) -> String {
    use oteryn_gameplay_quests::quest::classic_talk;
    if npc == crate::durability::npc_trade::sinatuki_exchange::NPC {
        if super::npc_item_exchanges::sinatuki_default_keyword(&admission.states.chat, text) {
            return DIALOGUE.sinatuki_keyword.into();
        }
        return String::new();
    }
    if npc == DIALOGUE.iriana
        && admission
            .states
            .chat
            .npc_talk()
            .and_then(|book| book.get(npc))
            .is_some_and(|entry| entry.matches_greeting(text))
    {
        return "hi".into();
    }
    if npc == classic_talk::ROTTIN {
        return classic_talk::rottin_keyword(text)
            .unwrap_or_default()
            .into();
    }
    use oteryn_gameplay_quests::quest::grave_danger;
    if npc == grave_danger::NPC && grave_danger::matches_report(text) {
        return DIALOGUE.grave_report.into();
    }
    if npc == storkus::DUST_COLLECTION.npc {
        return storkus::keyword(admission, command, text)
            .unwrap_or_default()
            .into();
    }
    let trimmed = text.trim();
    if npc == offer_topic::CYCLOPS {
        if trimmed.eq_ignore_ascii_case("yes") {
            return text.to_ascii_lowercase();
        }
        let unlocked = storkus::track(admission, command, DIALOGUE.friends_track)
            .is_some_and(|stage| (DIALOGUE.friends_first..=DIALOGUE.friends_last).contains(&stage));
        return offer_topic::keyword(&trimmed.to_ascii_lowercase(), unlocked).into();
    }
    trimmed.to_ascii_lowercase()
}

fn rottin_dialogue(
    topic: &Topic,
    text: &str,
    tracks: &std::collections::BTreeMap<String, i64>,
    refusal: impl FnOnce(&[String]) -> Option<Choice>,
) -> Option<Choice> {
    use oteryn_gameplay_quests::quest::{classic_dialogue, classic_talk};
    let topic = u8::try_from(topic.number)
        .ok()
        .map(classic_talk::Topic::Rottin);
    let selected = classic_talk::choose(classic_talk::ROTTIN, text, topic, tracks)?;
    if selected.deferred {
        return refusal(&["Sorry, not possible.".into()]);
    }
    let reply = selected
        .branches
        .iter()
        .map(|branch| classic_dialogue::reply(classic_talk::ROTTIN, branch))
        .collect::<Option<Vec<_>>>()?
        .into_iter()
        .flatten()
        .cloned()
        .collect();
    let next_topic = match selected.topic {
        Some(classic_talk::Topic::Rottin(topic)) => u16::from(topic),
        _ => 0,
    };
    Some(Choice {
        transition: selected.transition.map(str::to_owned),
        next_topic: Some(Topic::from(next_topic)),
        reply,
    })
}

#[cfg(test)]
#[test]
fn firewater_offer_requires_the_lazaran_handoff_and_selects_the_typed_callback()
-> Result<(), String> {
    use std::collections::BTreeMap;

    let loaded = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    let callbacks = reward_callbacks::offered_for(catalogue)?;
    let finale = callbacks
        .iter()
        .find(|row| row.key == "oteryn:quest-reward/unnatural-selection/firewater-return")
        .ok_or("Firewater Burn finale")?;
    let offers = &offers::embedded().ok_or("NPC offer registry")?.offers;
    let mut tracks = BTreeMap::new();
    let offers_finale = |tracks: &BTreeMap<String, i64>| {
        offers.iter().any(|row| {
            row.next_topic == finale.topic
                && row.admits(&finale.npc, 0, "mission", catalogue, tracks, None)
        })
    };
    assert!(!offers_finale(&tracks));
    for (index, name) in ["firewater-handoff", "firewater-start"]
        .into_iter()
        .enumerate()
    {
        let key = format!("oteryn:quest-reward/unnatural-selection/{name}");
        let row = callbacks.iter().find(|row| row.key == key).ok_or(&key)?;
        assert!(matches_reward_keyword(row, "mission"));
        if index == 0 {
            for state in &row.storage {
                tracks.insert(state.track.clone(), state.minimum);
            }
        }
        let transition = catalogue.transition(&key).ok_or(&key)?;
        for change in catalogue
            .evaluate(transition, &tracks, 0)
            .map_err(|error| format!("{error:?}"))?
        {
            tracks.insert(change.track, change.after);
        }
    }
    assert!(offers_finale(&tracks));
    assert!(matches_reward_keyword(finale, "yes"));
    let transition = catalogue.transition(&finale.key).ok_or("fenced exchange")?;
    assert!(transition.completes);
    let changes = catalogue
        .evaluate(transition, &tracks, 0)
        .map_err(|error| format!("{error:?}"))?;
    assert!(
        changes
            .iter()
            .any(|change| change.track.ends_with("/mission06") && change.after == 3)
    );
    Ok(())
}
