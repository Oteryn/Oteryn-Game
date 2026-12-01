//! Content selects a bounded exchange; the shared quest transaction owns every effect.
use super::super::{ComposedFreshAdmission, connection::UseCommand};
use super::quest_dialogue::{self, Choice, Step, Topic};
use super::*;
use oteryn_gameplay_quests::quest::reward_callbacks;
use oteryn_gameplay_quests::quest::world_callbacks::Storage;

#[cfg(test)]
mod fixture_offers;
mod offer_topic;
mod offers;
mod selection_facts;
mod storkus;
pub(super) use selection_facts::needs_facts;

#[cfg(test)]
use oteryn_gameplay_dispatch_npccmd::reward_offers::Offers;
#[cfg(any(test, feature = "test-support"))]
use oteryn_gameplay_dispatch_npccmd::reward_offers::offer_match;
pub(super) use oteryn_gameplay_dispatch_npccmd::reward_offers::{Offer, crystal_keyword};
use oteryn_gameplay_dispatch_npccmd::reward_offers::{RewardOrder, matches_reward_keyword};

fn offer_choice(offer: &Offer) -> Choice {
    Choice {
        transition: None,
        next_topic: (!offer.preserve_topic).then(|| Topic::from(offer.next_topic)),
        reply: offer.reply.clone(),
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

const TWENTY_MILES: &str = "oteryn:quest.twenty_miles_beneath_the_sea_quest";

fn twenty_miles_placement(
    npc: &str,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
    named: EntityRef,
) -> bool {
    let at = match npc {
        "oteryn:npc.guardian_of_the_deep_seas" => (33547, 31632, -14),
        "oteryn:npc.yeo" => (33660, 31989, -7),
        _ => return true,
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

// Crystal ruprecht.lua:136-149, after the independent offer and exchange branches.
const RUPRECHT_STORY: &[&str] = &[
    "Well, he does not really like it if someone tells his story ... but I do! A long, long time ago Santa was nothing but a greedy little dwarf. A real miser, I tell ya ...",
    "He was greedy even by dwarven standards. He would never share anything or give away the cheapest thing in his possession ...",
    "One day a woman came to his house and asked him for a cup of water ...",
    "Of course he refused. He even mocked her for being so naive. But what he did not know was that this woman was some kind of mighty faery or perhaps a goddess in disguise ...",
    "Be it as it may, the woman cursed old Santa, forcing him to share his fortune with everyone he met ...",
    "Santa was horrified. Of course, he could not bear the thought of sharing anything at all. So he went into hiding ...",
    "He hid in the most remote places in the world, but time and again someone found him out, and the curse made him share his wealth ...",
    "And know something? Old Santa actually came to like it! He saw the joy his presents brought, and this opened his old stony heart ...",
    "And he learned that this way his fortune gave him more joy and pleasure than it ever did when he locked it away. ...",
    "Over the years he turned it into a game. He hid somewhere to reward those who found him ...",
    "But once every year, on a very special day which happens to be his curse's anniversary, he goes out and brings presents to the people, and especially to the children ...",
    "Well, that is his story ... Nah, that's not a tear in my eye. It's just the wind, you know.",
];

pub(super) fn cledwyn_silver_trade(npc: &str, text: &str) -> bool {
    use oteryn_gameplay_quests::quest::npc_rules::msg_contains;

    npc == "oteryn:npc.cledwyn"
        && msg_contains(text, "silver")
        && !["token", "tokens", "information", "talk"]
            .iter()
            .any(|word| msg_contains(text, word))
}

pub(super) fn alternate_opening(
    catalogue: &oteryn_gameplay_quests::quest::QuestStateCatalogue,
    npc: &str,
    text: &str,
) -> Option<&'static str> {
    use oteryn_gameplay_quests::quest::npc_rules::NpcRuleCatalog;

    let (authored, has_source) = match (npc, text) {
        ("oteryn:npc.hairycles", "mission") => (
            "oteryn:quest-reward/ape-city/start",
            NpcRuleCatalog::runtime()
                .and_then(|rules| rules.admitted_for_npc(npc, catalogue))
                .is_ok_and(|rules| rules.is_some()),
        ),
        ("oteryn:npc.angus", "join") => (
            "oteryn:quest-reward/explorer-society/enrol-angus",
            catalogue
                .transition("oteryn:quest-reward/explorer-society/angus/enroll")
                .is_some(),
        ),
        ("oteryn:npc.mortimer", "join") => (
            "oteryn:quest-reward/explorer-society/enrol-mortimer",
            catalogue
                .transition("oteryn:quest-reward/explorer-society/mortimer/enroll")
                .is_some(),
        ),
        _ => return None,
    };
    (has_source && catalogue.transition(authored).is_some()).then_some(authored)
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
        if context.1 != joined || context.2 != "oteryn:npc.iriana" {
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
    let callbacks = reward_callbacks::offered_for(catalogue).ok()?;
    #[cfg(test)]
    let callbacks = admission
        .states
        .npc_conversations
        .fixture_callback_rows
        .get()
        .unwrap_or(&callbacks);
    let offers = offers::load(admission)?;
    let context = admission.states.npc_conversations.current_npc(
        &admission.states.chat,
        runtime,
        actor,
        command.game_session_id,
        intent,
    )?;
    let placement = twenty_miles_placement(
        &context.2,
        runtime,
        actor,
        command.game_session_id,
        intent.npc_actor,
    );
    // The authored Spike offers and hand-ins share a topic. Let them handle
    // matching commission dialogue before the older NPC rule programme.
    let spike_commission = matches!(
        context.2.as_str(),
        "oteryn:npc.gnomilly" | "oteryn:npc.gnombold" | "oteryn:npc.gnomargery"
    );
    let text = callback_keyword(admission, command, &context.2, &intent.text);
    let raw_text = intent.text.trim().to_ascii_lowercase();
    let amount_prompt = context.2 == "oteryn:npc.gnomally"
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
    let offers = offers
        .iter()
        .filter(|offer| !(amount_prompt && offer.npc == context.2 && offer.keywords == ["items"]));
    let santa_story = context.2 == "oteryn:npc.ruprecht"
        && oteryn_gameplay_quests::quest::npc_rules::msg_contains(&raw_text, "santa claus");
    let requests_offer = if matches!(context.2.as_str(), storkus::NPC | offer_topic::CYCLOPS) {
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
                && callback.key.starts_with("oteryn:quest-reward/travora/")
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
                    && !(awaiting_amount && offer.next_topic == 5)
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
                && topic.number == 116
                && oteryn_gameplay_quests::quest::npc_rules::msg_contains(&text, "yes")
            {
                append_story = false;
            }
            const EROTH_AUTHORED: &str = "oteryn:quest-reward/to-blind-the-enemy/";
            const EROTH_LEGACY: &str = "oteryn:quest-reward/elvenbane-mirror-";
            const EROTH_LEGACY_TRACK: &str =
                "oteryn:quest-progress/quest/u8_1/to_blind_the_enemy/questline";
            // Both Eroth programmes use the same NPC and confirmation topic.
            // New players start the authored journey; existing legacy saves
            // keep their route through the mirror and report.
            let eroth_uses_authored = (context.2 == "oteryn:npc.eroth"
                && catalogue
                    .transition("oteryn:quest-reward/to-blind-the-enemy/offer")
                    .is_some())
            .then(|| {
                tracks
                    .get(EROTH_LEGACY_TRACK)
                    .is_none_or(|stage| *stage <= 0)
                    || tracks
                        .get("oteryn:quest-progress/to-blind-the-enemy/mission")
                        .is_some_and(|stage| *stage > 0)
            });
            let callbacks = callbacks
                .iter()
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
                    Some(true) => !callback.key.starts_with(EROTH_LEGACY),
                    Some(false) => !callback.key.starts_with(EROTH_AUTHORED),
                    None => true,
                });
            // Crystal handles the report menu before commission requests.
            if topic.number == 1 {
                let report_names: &[&str] = match context.2.as_str() {
                    "oteryn:npc.gnomilly" => &["pacifiers", "release", "tracking", "killing"],
                    "oteryn:npc.gnombold" => &["charges", "fertilisation", "nests", "killing"],
                    "oteryn:npc.gnomargery" => &["delivery", "undercover", "temperature", "kill"],
                    _ => &[],
                };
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
                        reply: vec!["That's not a valid mission name.".into()],
                    });
                }
            }
            let offers = offers.filter(|offer| {
                eroth_uses_authored != Some(true)
                    || !offer.matches_npc(&context.2)
                    || !offer
                        .storage
                        .iter()
                        .any(|gate| gate.track == EROTH_LEGACY_TRACK)
            });
            // The Cyclops keeps each metal quote on refusal. Apply a failure
            // topic where the source changes it, including skirt delivery.
            failure_topic = match (context.2.as_str(), topic.number, text.as_str()) {
                (offer_topic::CYCLOPS, 9..=12, "yes") | ("oteryn:npc.yeo", 1, "yes") => Some(0),
                _ => None,
            };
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
            let eligible = |storage: &[Storage]| {
                storage.iter().all(|s| {
                    track_value(&s.track)
                        .is_some_and(|value| (s.minimum..=s.maximum).contains(&value))
                })
            };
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
                        && !(awaiting_amount && offer.next_topic == 5)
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
                        return Some(offer_choice(offer));
                    }
                }
                let amulet = context.2 == offer_topic::CYCLOPS && text == "amulet";
                if amulet {
                    match track_value("oteryn:quest-progress/qnpcfx/koshei/amulet") {
                        Some(1) => {
                            let started = track_value(
                                "oteryn:quest-progress/qnpcfx/koshei/amulet_started_at",
                            )?;
                            let remaining = started
                                .saturating_add(86400)
                                .saturating_sub(crate::gameplay_transport::unix_seconds()?);
                            if remaining > 0 {
                                return refusal(&[offer_topic::waiting_reply(remaining)], None);
                            }
                        }
                        Some(2) => {
                            return refusal(
                                &[
                                    "Lil' one already has mighty amulet. Big Ben no make another!"
                                        .into(),
                                ],
                                Some(0),
                            );
                        }
                        _ => {}
                    }
                }
                let topic = if amulet
                    || text == "mission"
                        && matches!(
                            context.2.as_str(),
                            oteryn_gameplay_quests::quest::classic_talk::ROTTIN | storkus::NPC
                        ) {
                    0
                } else {
                    topic.number
                };
                let mut choice = (|| {
                    let meets_requirements = |c: &reward_callbacks::RewardCallback| {
                        c.meets_track_requirements(catalogue, tracks)
                    };
                    let matching_stage = callbacks.clone().filter(|c| {
                        c.carried_item.is_none()
                            && (c.quest != TWENTY_MILES || placement)
                            && c.npc == context.2
                            && c.topic == topic
                            && matches_reward_keyword(c, &text)
                            && skip_opening != Some(c.key.as_str())
                            // Hairycles continues a saved source journey before
                            // offering the start of the separate authored route.
                            && !(c.key == "oteryn:quest-reward/ape-city/start"
                                && tracks
                                    .get("oteryn:quest-progress/quest/u7_6/the_ape_city/questline")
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
                            && (c.quest == TWENTY_MILES || meets_requirements(c))
                    });
                    // Both programmes can teach Melchior's single greeting. The
                    // active Appease stage owns it when its transition is eligible.
                    let appease_greeting = context.2 == "oteryn:npc.melchior"
                        && matching_stage.clone().any(|c| {
                            c.key == "oteryn:quest-reward/tibia-tales/appease-learn-greeting"
                        });
                    let matching_stage = matching_stage.filter(|c| {
                        !appease_greeting || c.key != "oteryn:quest-reward/marid-melchior-greeting"
                    });
                    let mut selected = matching_stage.clone().filter(|c| {
                        (c.quest != TWENTY_MILES || meets_requirements(c))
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
                        if callback
                            .key
                            .starts_with("oteryn:quest-reward/l2-cael-tome-")
                            || callback.key
                                == "oteryn:quest-reward/oramond/native-roots-report-food"
                        {
                            failure_topic = Some(0);
                        }
                        return Some(Choice {
                            transition: Some(callback.key.clone()),
                            next_topic: Some(Topic::from(callback.next_topic)),
                            reply: if callback.npc == "oteryn:npc.gnome_trooper"
                                && callback
                                    .key
                                    .starts_with("oteryn:quest-reward/l12-spike-parcel-")
                            {
                                failure_reply = vec!["But you don't have it...".into()];
                                failure_topic = Some(0);
                                let phase = track_value(
                                    "oteryn:quest-progress/spike/lower/parcel/progress",
                                )?;
                                let lines = [
                                    "It's a pipe! What can be more relaxing for a gnome than to smoke his pipe after a day of duty at the front. At least it's a chance to do something really dangerous after all!",
                                    "Ah, a letter from home! Oh - I had no idea she felt that way! This is most interesting!",
                                    "It's a model of the gnomebase Alpha! For self-assembly! With toothpicks...! Yeeaah...! I guess.",
                                    "A medal of honour! At last they saw my true worth!",
                                ];
                                vec![
                                    lines
                                        .get(usize::try_from(phase.checked_sub(1)?).ok()?)?
                                        .to_string(),
                                ]
                            } else {
                                callback.reply.clone()
                            },
                        });
                    }
                    // Crystal storkus.lua:121-141 displays 20 minus the saved counter
                    // for an empty deposit and resets the topic.
                    if context.2 == storkus::NPC
                        && topic == storkus::COLLECTION_TOPIC
                        && let Some(saved) = track_value(storkus::DUST)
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
                        if callback
                            .key
                            .starts_with("oteryn:quest-reward/l2-cael-tome-")
                        {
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
                        choice = Some(offer_choice(offer));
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
                let cave_purchase = offer.npc == "oteryn:npc.gnommander" && offer.topic == 20;
                if let Some(cooldown) = &offer.cooldown {
                    let reported = track_value(&cooldown.track)?;
                    let now = crate::gameplay_transport::unix_seconds()?;
                    let remaining =
                        i64::from(cooldown.seconds).saturating_sub(now.saturating_sub(reported));
                    if remaining > 0 {
                        return refusal(
                            &[format!(
                                "Sorry, you have to wait {} seconds before this task gets available again.",
                                remaining - 1
                            )],
                            None,
                        );
                    }
                }
                if !meets_level(offer.minimum_level, offer.maximum_level) {
                    if cave_purchase {
                        return refusal(&["You do not have enough level yet.".into()], Some(0));
                    }
                    if offer.cooldown.is_some()
                        && let Some(level) = offer.minimum_level
                    {
                        let line = match offer.maximum_level {
                            Some(max) => format!(
                                "Sorry, you are not on the required range of levels [{level}-{max}]."
                            ),
                            None => format!(
                                "Sorry, you are not on the required minimum level [{level}]."
                            ),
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
                        (21, Some(_)) => Some("You already have that outfit."),
                        (22 | 23, None) => Some("You do not have the Cave Explorer outfit."),
                        (22, Some(bits)) if bits & 1 != 0 => Some("You already have that addon."),
                        (23, Some(bits)) if bits & 2 != 0 => Some("You already have that addon."),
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
                let mut choice = offer_choice(offer);
                choice.transition.clone_from(&offer.transition);
                if context.2 == storkus::NPC
                    && text == "mission"
                    && offer.next_topic == storkus::COLLECTION_TOPIC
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
                c.carried_item.is_none()
                    && c.npc == context.2
                    && c.topic == topic.number
                    && matches_reward_keyword(c, &text)
                    // The wolf and swan also use "mission" to start their chapters.
                    // Their hand-ins claim it only in the eligible reward pass above.
                    && !matches!(
                        c.key.as_str(),
                        "oteryn:quest-reward/threatened-dreams/wolf-fur-report"
                            | "oteryn:quest-reward/threatened-dreams/swan-feather-return"
                    )
            });
            let callback = matching.next()?;
            // Iriana greets normally until a wrong bridge has actually lost the pursuit.
            if callback.key == "oteryn:quest-reward/authored/top-of-the-city/restart-pursuit"
                && !eligible(&callback.storage)
            {
                return None;
            }
            let other = matching.next();
            if !callback.accepts_npc_match(other.is_some()) {
                // Eroth uses "mission" both before accepting and for the terminal
                // report. When neither stage applies, the terminal source owns
                // the refusal, including on a new connection after completion.
                if let Some(other) = other
                    && context.2 == "oteryn:npc.eroth"
                    && callback.quest == other.quest
                    && matching.next().is_none()
                    && let Some(terminal) = [callback, other].into_iter().find(|c| c.completes)
                {
                    return refusal(
                        &terminal.failure_reply,
                        terminal.failure_topic.or(failure_topic),
                    );
                }
                return None;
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
                reply: callback.reply.clone(),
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
            step.append_reply(RUPRECHT_STORY);
        }
        step.with_refusal(refused)
            .with_quote_retirement(clear_topic_on_refusal)
            .with_shop_window(open_shop)
    })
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
    reward_callbacks::offered_for(catalogue).is_ok_and(|callbacks| {
        callbacks.iter().any(|callback| {
            callback.npc == context.2
                && (callback.quest != TWENTY_MILES || placement)
                && (callback.topic == topic
                    || requested
                    || (callback.npc == "oteryn:npc.gnommander" && crystal_keyword(&text, "yes"))
                    // The forge requires a specific offer before it accepts yes.
                    || callback.key == "oteryn:quest-reward/qc-obsidian-draconian-steel")
                && matches_reward_keyword(callback, &text)
        })
    })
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
            return "nupi".into();
        }
        return String::new();
    }
    if npc == "oteryn:npc.iriana"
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
        return "report".into();
    }
    if npc == storkus::NPC {
        return storkus::keyword(admission, command, text)
            .unwrap_or_default()
            .into();
    }
    let trimmed = text.trim();
    if npc == offer_topic::CYCLOPS {
        if trimmed.eq_ignore_ascii_case("yes") {
            return text.to_ascii_lowercase();
        }
        let unlocked = storkus::track(
            admission,
            command,
            "oteryn:quest-progress/questpc7/friends/program",
        )
        .is_some_and(|stage| (1..=15).contains(&stage));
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
