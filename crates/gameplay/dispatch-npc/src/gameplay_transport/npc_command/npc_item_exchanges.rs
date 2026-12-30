//! Fixed source item exchange dialogue over the existing NPC item transaction.
//! Al Dee: npc-br revid420190; Uzgod and Seymour: saved quest Wiki transcripts.
use super::super::npc_trade_command;
use super::host::{NativeItemWeights, NpcHost, NpcOwner, UseCommand};
use super::*;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::npc_trade::{
    NpcTradeCause, NpcTradeCoins, NpcTradeError, NpcTradeRequest, NpcTradeSide, sinatuki_exchange,
};
use crate::foundation::{CommandId, CommandRef};
use oteryn_protocol_oteryn::npc_service::NpcTalkIntent;

#[path = "oriental_trader.rs"]
mod oriental_trader;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Recipe {
    npc: &'static str,
    keyword: &'static str,
    #[serde(default)]
    aliases: Vec<&'static str>,
    output: &'static str,
    prompt: Option<&'static str>,
    success: &'static str,
    cancel: Option<&'static str>,
    /// Said when the player confirms without the wanted items.
    missing: Option<&'static str>,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct NpcItemExchangesContent {
    #[serde(rename = "source")]
    _source: &'static str,
    confirm: &'static str,
    decline: &'static str,
    sinatuki_keyword: &'static str,
    pick: Recipe,
    knife: Recipe,
    present: Recipe,
}
// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static EXCHANGES: std::sync::LazyLock<NpcItemExchangesContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/npcs/item-exchanges.json"
    ))
    .expect("invalid npc item exchanges content")
});

impl Recipe {
    fn matches(&self, words: &[String]) -> bool {
        use oteryn_gameplay_npc::greeting;
        std::iter::once(self.keyword)
            .chain(self.aliases.iter().copied())
            .any(|phrase| greeting::contains_words(words, &greeting::words(phrase)))
    }
}

#[test]
fn npc_item_exchanges_content_invariants() {
    use oteryn_gameplay_npc::greeting::words;
    assert!(EXCHANGES.pick.matches(&words("Small Axe!")));
    assert!(!EXCHANGES.pick.matches(&words("small battle axe")));
    assert!(!EXCHANGES.knife.matches(&words("small axe")));
    let recipes = [&EXCHANGES.pick, &EXCHANGES.knife, &EXCHANGES.present];
    assert_eq!(
        recipes
            .map(|r| r.npc)
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        3
    );
    assert!(
        recipes
            .iter()
            .all(|r| recipe(r.npc).is_some_and(|found| found.output == r.output))
    );
}

fn recipe(npc: &str) -> Option<&'static Recipe> {
    [&EXCHANGES.pick, &EXCHANGES.present, &EXCHANGES.knife]
        .into_iter()
        .find(|recipe| recipe.npc == npc)
}

pub(super) fn sinatuki_default_keyword(chat: &ChatRuntime, text: &str) -> bool {
    super::reward_callbacks::crystal_keyword(&text.to_ascii_lowercase(), EXCHANGES.sinatuki_keyword)
        && chat
            .npc_talk()
            .and_then(|book| book.get(sinatuki_exchange::NPC))
            .is_none_or(|entry| !entry.matches_focus_or_dialogue(text))
}

pub(super) async fn talk<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: &NpcTalkIntent,
) -> Option<NpcTalkOutcome> {
    let rejected = crate::gameplay_transport::npc_command::refused_talk;
    let unknown = || NpcTalkOutcome {
        unknown: true,
        ..rejected()
    };
    let reference = CommandRef::new(
        command.game_session_id,
        CommandId::new(command.command_id).ok()?,
    );
    let occurrence = npc_trade_command::occurrence(
        command.game_session_id,
        command.command_id,
        intent.npc_actor,
    );
    let yes = intent.text.trim().eq_ignore_ascii_case(EXCHANGES.confirm);
    let chat = admission.host.chat();
    // The fixed-exchange writer accepted a standalone keyword anywhere in the
    // message. Its exact command/actor receipt survives changes to fresh dialogue.
    let fish_replay = oteryn_gameplay_npc::greeting::words(&intent.text)
        .iter()
        .any(|word| word == EXCHANGES.sinatuki_keyword)
        || sinatuki_default_keyword(chat, &intent.text);
    // Exact durable replay precedes the live NPC, inventory and conversation. A removed
    // source or ended dialogue cannot make a committed exchange run a second time.
    if (yes || fish_replay)
        && !super::first_dispatch(admission, command)
        && let Some(fence) = command.item_fence
    {
        let Ok(budget) = super::host::AdmissionRetryBudget::for_foreground_command(admission.root)
        else {
            return Some(unknown());
        };
        match budget
            .retry_command_guard(async || {
                match admission
                    .root
                    .read_npc_trade(
                        admission.character,
                        fence.character_id,
                        reference,
                        occurrence,
                    )
                    .await
                {
                    Err(NpcTradeError::Unavailable(error)) => Err(error),
                    result => Ok(result),
                }
            })
            .await
        {
            Ok(Ok(Some(receipt)))
                if receipt.side == NpcTradeSide::Exchange
                    && if fish_replay {
                        receipt.npc_key == sinatuki_exchange::NPC
                    } else {
                        recipe(&receipt.npc_key).is_some()
                    } =>
            {
                return Some(NpcTalkOutcome {
                    inventory_changed: true,
                    ..NpcTalkOutcome::only(NpcIntentDisposition::Ok)
                });
            }
            Ok(Ok(None)) => {}
            Err(_) => return Some(unknown()),
            _ => return Some(rejected()),
        }
    }
    let runtime = admission.runtime.lock().await;
    let npc =
        service_context::live_npc(&runtime, actor, command.game_session_id, intent.npc_actor)?;
    let recipe = recipe(&npc.key);
    if recipe.is_none() && npc.key != crate::durability::npc_trade::yasir() {
        return None;
    }
    // An NPC may also own unrelated quest dialogue. Select our exact recipe
    // before touching ordinary conversation state; unmatched text falls through.
    // New Sinatuki hand-ins use the quest reward transaction, while the
    // receipt read above keeps already committed fixed exchanges replayable.
    use oteryn_gameplay_quests::quest::pick_quest;
    let mut confirmed = false;
    let mut pick_quest_exchange = false;
    let step = if let Some(recipe) = recipe {
        Some(quest_dialogue::prepare(
            admission,
            actor,
            command,
            intent,
            &runtime,
            |context, topic, fresh, tracks| {
                if context.2 != recipe.npc {
                    return None;
                }
                let words = oteryn_gameplay_npc::greeting::words(&intent.text);
                let (line, next) = if recipe.matches(&words) {
                    (recipe.prompt, 1)
                } else if !fresh
                    && topic.number == 1
                    && topic.value.as_deref() == Some(recipe.output)
                    && yes
                {
                    confirmed = true;
                    pick_quest_exchange = recipe.npc == EXCHANGES.pick.npc
                        && tracks.get(pick_quest::TRACK) == Some(&2);
                    (Some(recipe.success), 0)
                } else if !fresh
                    && topic.number == 1
                    && topic.value.as_deref() == Some(recipe.output)
                    && words.iter().any(|w| w == EXCHANGES.decline)
                {
                    (recipe.cancel, 0)
                } else {
                    return None;
                };
                Some(quest_dialogue::Choice {
                    transition: pick_quest_exchange.then(|| pick_quest::EXCHANGE.to_owned()),
                    next_topic: Some(quest_dialogue::Topic {
                        number: next,
                        value: (next == 1).then(|| recipe.output.to_owned()),
                    }),
                    reply: line.into_iter().map(str::to_owned).collect(),
                })
            },
        )?)
    } else {
        None
    };
    let ordinary = admission.host.npc_conversations().talk_in(
        chat,
        &runtime,
        actor,
        command.game_session_id,
        intent,
        admission.host.owner_now(),
        super::host::pinned_index(&runtime, admission.active_generation),
    );
    if ordinary.disposition != NpcIntentDisposition::Ok {
        return Some(ordinary);
    }
    let Some(recipe) = recipe else {
        let opened = oriental_trader::opened_source(&runtime, intent, &ordinary);
        drop(runtime);
        if let Some(source) = opened {
            // A failed grant keeps the open window; see `grant_on_open`.
            let _granted = oriental_trader::grant_on_open(admission, command, source).await;
        }
        return Some(ordinary);
    };
    let context = admission.host.npc_conversations().current_npc(
        admission.host.chat(),
        &runtime,
        actor,
        command.game_session_id,
        intent,
    );
    let coins = bank_coin_definitions(admission, &runtime);
    drop(runtime);
    if !confirmed {
        return Some(quest_dialogue::apply(admission, actor, command, intent.clone(), step?).await);
    }
    let Some(fence) = command.item_fence else {
        return Some(rejected());
    };
    let Some(permit) = admission.host.optional_spell_lane_permit().await else {
        return Some(rejected());
    };
    if !admission
        .host
        .trade_physical_service(command.game_session_id)
    {
        return Some(rejected());
    }
    if pick_quest_exchange {
        drop(permit);
        return Some(quest_dialogue::apply(admission, actor, command, intent.clone(), step?).await);
    }
    let Some(native) = admission
        .active_generation
        .and_then(crate::content::ActiveGeneration::native_gameplay)
    else {
        return Some(rejected());
    };
    let Some(index) = native.item_index() else {
        return Some(rejected());
    };
    let Some((gold, platinum, crystal)) = coins else {
        return Some(rejected());
    };
    let Some(revision) = index.revision(recipe.output) else {
        return Some(rejected());
    };
    let definition = TypedDefinitionRef {
        family: "Item".into(),
        production_key: recipe.output.into(),
        revision_ref: revision.into(),
    };
    let Ok(item) = super::host::generation_item_facts(native, &definition) else {
        return Some(rejected());
    };
    let backpack = match admission
        .root
        .observe_character_backpack(admission.character, fence.character_id)
        .await
    {
        Ok(Some(current)) => {
            match super::host::generation_item_facts(native, &current.backpack.definition) {
                Ok(facts) => facts,
                Err(_) => return Some(rejected()),
            }
        }
        Ok(None) => return Some(rejected()),
        Err(crate::durability::item_transfer::ItemTransferError::Unavailable(error)) => {
            return Some(super::NpcReadRefusal::Durability(error).reply(
                intent,
                command,
                "npc_exchange_backpack",
            ));
        }
        Err(_) => return Some(rejected()),
    };
    {
        let runtime = admission.runtime.lock().await;
        let states = admission.host.spell_states().lock().await;
        if states.is_dead(actor)
            || !states.spell_idle(&runtime, actor, command.game_session_id)
            || admission.host.npc_conversations().current_npc(
                admission.host.chat(),
                &runtime,
                actor,
                command.game_session_id,
                intent,
            ) != context
        {
            return Some(rejected());
        }
    }
    if permit.check_scope(fence.runtime_scope).is_err() {
        return Some(rejected());
    }
    let Some(context) = context else {
        return Some(rejected());
    };
    let id =
        |tag: &[u8]| npc_trade_command::derived(tag, command.game_session_id, command.command_id);
    let request = NpcTradeRequest {
        shopping_bag: None,
        include_equipped: false,
        fluid_subtype: None,
        full_charges: None,
        cause: NpcTradeCause {
            npc_key: recipe.npc.into(),
            catalogue_revision: context.0,
            offer_index: 0,
            side: NpcTradeSide::Exchange,
            occurrence,
        },
        command: reference,
        quantity: 1,
        unit_price: 0,
        offer_count: 1,
        item,
        transaction_id: id(b"oteryn:pick-exchange.transaction:v1"),
        event_id: id(b"oteryn:pick-exchange.event:v1"),
        occurred_at_unix_ms: npc_trade_command::unix_ms_now(),
        output_item_instance_ids: [
            id(b"oteryn:pick-exchange.output1:v1"),
            id(b"oteryn:pick-exchange.output2:v1"),
            id(b"oteryn:pick-exchange.output3:v1"),
        ],
        coins: NpcTradeCoins {
            gold,
            platinum,
            crystal,
        },
        backpack,
    };
    let result = if recipe.npc == EXCHANGES.knife.npc {
        admission
            .root
            .exchange_obsidian_knife(
                admission.character,
                admission.holder,
                fence,
                request,
                &NativeItemWeights(native).with_suspended_imbuements(&admission.0, None),
            )
            .await
    } else if recipe.npc == EXCHANGES.present.npc {
        admission
            .root
            .exchange_present_for_helmet(
                admission.character,
                admission.holder,
                fence,
                request,
                &NativeItemWeights(native).with_suspended_imbuements(&admission.0, None),
            )
            .await
    } else {
        admission
            .root
            .exchange_small_axe_for_pick(
                admission.character,
                admission.holder,
                fence,
                request,
                &NativeItemWeights(native).with_suspended_imbuements(&admission.0, None),
            )
            .await
    };
    match result {
        Ok(_) => {
            let mut outcome =
                quest_dialogue::apply(admission, actor, command, intent.clone(), step?).await;
            // The transaction committed even if the conversation ended before publication.
            if outcome.disposition != NpcIntentDisposition::Ok {
                outcome = NpcTalkOutcome::only(NpcIntentDisposition::Ok);
            }
            outcome.inventory_changed = true;
            Some(outcome)
        }
        // The step that ends the offer runs only after the commit, so the offer stays open.
        Err(NpcTradeError::Unavailable(error)) if error.is_holder_unavailable() => Some(
            super::NpcReadRefusal::Durability(error).reply(intent, command, "npc_exchange_commit"),
        ),
        Err(NpcTradeError::Unavailable(_)) => Some(unknown()),
        // Crystal uzgod.lua:71-73: the offer ends with its line when the items are not there.
        Err(NpcTradeError::ItemNotFound) => {
            let Some(missing) = recipe.missing else {
                return Some(rejected());
            };
            let step = step?.with_reply(vec![missing.into()]);
            Some(quest_dialogue::apply(admission, actor, command, intent.clone(), step).await)
        }
        Err(_) => Some(rejected()),
    }
}
