use std::sync::Arc;

use super::*;
use crate::content::item_ref::ItemDefinitionIndex;
use crate::content::{ProjectV2DefinitionRef, ProjectV2Family};
use crate::foundation::{MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements};
use crate::gameplay_transport::npc_talk::{NpcTalkBook, NpcTalkEntry};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::test_runtime::runtime_with_capacity;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

const BASE: u64 = 10_000_000;

fn at(micros: u64) -> SemanticTimeMicros {
    SemanticTimeMicros::from_micros(micros)
}

/// A player at the entry tile and an NPC `distance` tiles east of it.
fn fixture(distance: u32) -> (ChannelRuntimeV1, ExactActorRef, GameSessionId, EntityRef) {
    fixture_for(distance, "oteryn:npc.alice")
}

fn fixture_for(
    distance: u32,
    key: &str,
) -> (ChannelRuntimeV1, ExactActorRef, GameSessionId, EntityRef) {
    let (mut runtime, actor, session) = runtime_with_capacity(0x71, 3);
    runtime
        .initialize_first_entry_position(actor)
        .expect("position");
    let spot = runtime
        .read_actor_position(actor)
        .expect("position")
        .position();
    let table = NpcPlacementTable {
        npcs: vec![NpcPlacements {
            key: key.to_owned(),
            placements: vec![NpcPlacement {
                floor: -i8::try_from(spot.floor).expect("floor"),
                y: u16::try_from(spot.y).expect("y"),
                x: u16::try_from(spot.x + i32::try_from(distance).expect("distance")).expect("x"),
                direction: MovementFacing::South,
            }],
        }],
    };
    runtime.place_npcs(&table, |_| true, true).expect("placed");
    let npc = runtime.visible_entities().npcs[0];
    let reference = EntityRef {
        identity: npc.actor.placement_identity(),
        generation: npc.generation,
    };
    (runtime, actor, session, reference)
}

fn book() -> NpcTalkBook {
    NpcTalkBook::default().with(
        "oteryn:npc.alice",
        NpcTalkEntry::new("Alice", Some("Alice buys and sells goods.")),
    )
}

/// The chat state of the session: admitted, serving capability 3, with the NPC book installed.
fn chat_of(session: GameSessionId) -> ChatRuntime {
    chat_with(session, Arc::new(book()))
}

/// The talk book is installed once per Channel, so a test with another book starts here.
fn chat_with(session: GameSessionId, book: Arc<NpcTalkBook>) -> ChatRuntime {
    let chat = ChatRuntime::default();
    chat.admit(session, "Aela", at(BASE));
    chat.set_npc_service(session);
    chat.install_npc_talk(book);
    chat
}

fn intent(npc_actor: EntityRef, text: &str) -> NpcTalkIntent {
    NpcTalkIntent {
        npc_actor,
        text: text.to_owned(),
    }
}

#[test]
fn native_focus_without_literal_greeting_is_wire_encodable() {
    let (runtime, actor, session, npc) = fixture(2);
    let conversations = NpcConversations::default();
    let chat = ChatRuntime::default();
    chat.admit(session, "Aela", at(BASE));
    chat.set_npc_service(session);
    chat.install_npc_talk(Arc::new(NpcTalkBook::default().with(
        "oteryn:npc.alice",
        NpcTalkEntry::new("Alice", Some("Ask me about a task.")).with_source_greeting(""),
    )));
    let greeting = conversations.talk(
        &chat,
        &runtime,
        actor,
        session,
        &intent(npc, "hi"),
        at(BASE),
    );
    assert_eq!(greeting.disposition, NpcIntentDisposition::Ok);
    let focus = greeting.conversation.expect("focus is still opened");
    assert_eq!(focus.open, Some((npc, NpcConversationState::Open)));
    oteryn_protocol_oteryn::npc_service::encode_npc_conversation(&focus)
        .expect("a focus-only native greeting must be valid on the real wire");
    assert!(focus.lines.is_empty(), "no source greeting is invented");
    let next = conversations.talk(
        &chat,
        &runtime,
        actor,
        session,
        &intent(npc, "job"),
        at(BASE + 1),
    );
    assert_eq!(next.disposition, NpcIntentDisposition::Ok);
    let answer = next.conversation.expect("conversation remains usable");
    assert_eq!(answer.lines, ["Ask me about a task."]);
    oteryn_protocol_oteryn::npc_service::encode_npc_conversation(&answer).expect("normal reply");
}

fn authored_merchant_model() -> Result<crate::content::NpcServiceModel, Box<dyn std::error::Error>>
{
    let catalogue = crate::content::NpcDataCatalogue::load(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content"),
        std::ffi::OsStr::new("world"),
        crate::content::npc_catalogue_preproduction_limits(),
    )?;
    Ok(catalogue.service_model_for_project()?)
}

#[test]
fn all_authored_merchants_with_dialogue_are_in_the_live_talk_book()
-> Result<(), Box<dyn std::error::Error>> {
    let model = authored_merchant_model()?;
    use oteryn_gameplay_quests::quest::{authored_bindings, npc_rules, reward_callbacks};
    let programs = npc_rules::NpcRuleCatalog::runtime()?;
    let authored = authored_bindings::native_dialogue_npcs()?;
    let rewards = reward_callbacks::load()?;
    let native = programs
        .programs()
        .iter()
        .flat_map(|program| program.document.rules.iter().map(|rule| rule.npc.as_str()))
        .chain(
            rewards
                .iter()
                .filter(|reward| reward.carried_item.is_none())
                .map(|reward| reward.npc.as_str()),
        )
        .chain(std::iter::once("oteryn:npc.viola"))
        .chain(authored.iter().map(String::as_str))
        .collect::<std::collections::BTreeSet<_>>();
    let book =
        NpcTalkBook::from_model_with_native_quests(&model, &native.into_iter().collect::<Vec<_>>());
    let missing: Vec<_> = model
        .npcs()
        .iter()
        .filter(|(reference, npc)| {
            book.get(&reference.key).is_none()
                && npc.dialogue.is_some()
                && npc.services.iter().any(|service| {
                    model.services().get(service).is_some_and(|entry| {
                        !entry.offers.is_empty() || !entry.held_offers.is_empty()
                    })
                })
        })
        .map(|(reference, _)| reference.key.as_str())
        .collect();
    assert!(
        missing.is_empty(),
        "missing authored merchants ({}): {missing:?}",
        missing.len()
    );
    assert!(
        !book
            .get("oteryn:npc.blind_orc")
            .ok_or("Blind Orc catalogue entry")?
            .matches_greeting("hi"),
        "standard greetings must not bypass the Blind Orc's Orcish negotiation"
    );
    Ok(())
}

#[test]
fn authored_merchant_greeting_opens_focus_and_trade() -> Result<(), Box<dyn std::error::Error>> {
    let model = authored_merchant_model()?;
    let book = Arc::new(NpcTalkBook::from_model(&model));
    for (key, item_key) in [
        ("oteryn:npc.xodet", "oteryn:item.tibia.i266"),
        ("oteryn:npc.coltrayne", "oteryn:item.tibia.i21470"),
    ] {
        let (runtime, actor, session, npc) = fixture_for(2, key);
        let chat = chat_with(session, Arc::clone(&book));
        let conversations = NpcConversations::default();
        let greeting = conversations.converse(&chat, &runtime, actor, session, &intent(npc, "hi"));
        assert_eq!(greeting.disposition, NpcIntentDisposition::Ok, "{key}");
        let greeting = greeting.conversation.ok_or("merchant greeting")?;
        assert_eq!(greeting.open, Some((npc, NpcConversationState::Open)));
        let source = model
            .npcs()
            .iter()
            .find(|(reference, _)| reference.key == key)
            .and_then(|(_, npc)| npc.bank_dialogue.as_ref())
            .ok_or("authored merchant dialogue")?;
        assert_eq!(greeting.lines, source.greet, "{key}");
        let offer = book
            .get(key)
            .ok_or("merchant talk entry")?
            .offers()
            .iter()
            .find(|offer| {
                offer.item.key == item_key
                    && offer.direction == ProjectV2ServiceOfferDirection::SellToPlayer
            })
            .ok_or("authored offer sale")?;
        let index = ItemDefinitionIndex::decode(&serde_json::to_vec(&serde_json::json!({
            "schema": crate::content::item_ref::ITEM_KEYS_SCHEMA,
            "records": [[item_key, offer.item.revision]],
        }))?)?;
        let trade = conversations.talk_in(
            &chat,
            &runtime,
            actor,
            session,
            &intent(npc, "trade"),
            at(BASE),
            Some(&index),
        );
        assert_eq!(trade.disposition, NpcIntentDisposition::Ok);
        assert_eq!(
            trade.conversation.ok_or("merchant trade reply")?.lines,
            source.send_trade
        );
        let window = trade.window.ok_or("merchant trade window")?;
        let (seller, catalogue_revision) = window.open.ok_or("open trade window")?;
        assert_eq!(seller, npc);
        let buy = &NpcTradeIntent {
            npc_actor: npc,
            catalogue_revision,
            offer_index: 0,
            side: NpcTradeSide::Buy,
            quantity: 1,
            expected_unit_price: u32::try_from(offer.unit_price)?,
        };
        assert_eq!(
            conversations
                .trade_in(&chat, &runtime, actor, session, buy, Some(&index))
                .map_err(|_| "merchant must accept the displayed purchase quote")?
                .item_key,
            item_key
        );
    }
    Ok(())
}

#[test]
fn authored_merchant_without_a_walkaway_line_closes_silently()
-> Result<(), Box<dyn std::error::Error>> {
    let model = authored_merchant_model()?;
    let book = Arc::new(NpcTalkBook::from_model(&model));
    let (runtime, actor, session, npc) = fixture_for(TALK_RANGE_TILES + 1, "oteryn:npc.coltrayne");
    let chat = chat_with(session, book);
    let npc_actor = runtime.visible_entities().npcs[0].actor;
    let conversations = NpcConversations::default();
    let focus = || {
        chat.converse(session, |engaged| *engaged = Some(npc_actor))
            .ok_or("merchant focus")
    };

    focus()?;
    let closed = conversations.converse(&chat, &runtime, actor, session, &intent(npc, "trade"));
    assert_eq!(closed.disposition, NpcIntentDisposition::NotInRange);
    let closed = closed.conversation.ok_or("explicit range closure")?;
    assert_eq!(closed.open, None);
    assert!(closed.lines.is_empty());

    focus()?;
    assert!(chat.close_out_of_range(&runtime, session));
    assert_eq!(chat.engaged(session), None);
    assert!(
        conversations
            .follow(&chat, &runtime, session, None)
            .is_none()
    );
    Ok(())
}

#[test]
fn lubo_shop_focus_and_paradox_topic_emit_distinct_npc_deltas() {
    use crate::foundation::decode_wire_envelope;
    use oteryn_gameplay_dispatch_core::gameplay_transport::connection::npc_conversation_delta;
    use oteryn_protocol_oteryn::decode_state_delta;
    use oteryn_protocol_oteryn::npc_service::{
        STATE_DOMAIN_NPC_CONVERSATION, decode_npc_conversation,
    };

    let key = "oteryn:npc.lubo";
    let catalogue = crate::content::NpcDataCatalogue::load(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content"),
        std::ffi::OsStr::new("world"),
        crate::content::npc_catalogue_preproduction_limits(),
    )
    .expect("committed NPC catalogue");
    let model = catalogue
        .service_model_for_project()
        .expect("service model");
    let book = NpcTalkBook::from_model_with_native_quests(&model, &[key]);
    let (runtime, actor, session, npc) = fixture_for(2, key);
    let chat = chat_with(session, Arc::new(book));
    let conversations = NpcConversations::default();
    let say = |text, micros| {
        conversations.talk(
            &chat,
            &runtime,
            actor,
            session,
            &intent(npc, text),
            at(micros),
        )
    };

    let unfocused = say("crunor's cottage", BASE);
    assert_eq!(unfocused.disposition, NpcIntentDisposition::NoConversation);
    assert!(unfocused.conversation.is_none());

    // TibiaWiki Lubo transcript and the Fandom Paradox Tower Quest spoiler.
    for (revision, text, expected) in [
        (
            0,
            "hello",
            "Welcome to my adventurer shop, Aela! What do you need?",
        ),
        (
            1,
            "crunor's cottage",
            "Ah yes, I remember my grandfather talking about that name. This house used to be an inn a long time ago. My family bought it from some of these flower guys.",
        ),
    ] {
        let outcome = say(text, BASE + (revision + 1) * 300_000);
        assert_eq!(outcome.disposition, NpcIntentDisposition::Ok, "{text}");
        let mut conversation = outcome.conversation.expect("conversation update");
        for line in &mut conversation.lines {
            *line = oteryn_gameplay_npc::quest_greetings::render_player_name(line, "Aela");
        }
        let (_, frame, _) =
            npc_conversation_delta(1, revision, revision, &conversation).expect("NPC delta");
        let envelope = decode_wire_envelope(&frame).expect("envelope");
        let delta = decode_state_delta(envelope.payload()).expect("state delta");
        assert_eq!(delta.domain_id, STATE_DOMAIN_NPC_CONVERSATION);
        assert_eq!(
            (delta.base_revision, delta.new_revision),
            (revision, revision + 1)
        );
        let decoded = decode_npc_conversation(delta.payload).expect("NPC conversation");
        assert_eq!(decoded.open, Some((npc, NpcConversationState::Open)));
        assert_eq!(decoded.lines, [expected], "{text}");
    }
}

#[test]
fn a_conversation_opens_answers_and_closes() {
    let (runtime, actor, session, npc) = fixture(2);
    let conversations = NpcConversations::default();
    let chat = chat_of(session);
    let say = |text: &str, micros| {
        conversations.talk(
            &chat,
            &runtime,
            actor,
            session,
            &intent(npc, text),
            at(micros),
        )
    };
    let greeted = say("hello", BASE);
    assert_eq!(greeted.disposition, NpcIntentDisposition::Ok);
    let conversation = greeted.conversation.expect("payload");
    assert_eq!(conversation.open, Some((npc, NpcConversationState::Open)));
    assert_eq!(
        conversation.lines,
        vec!["Greetings, I am Alice.".to_owned()]
    );
    let topic = say("job", BASE + 300_000);
    assert_eq!(
        topic.conversation.expect("payload").lines,
        vec!["Alice buys and sells goods.".to_owned()]
    );
    let farewell = say("bye", BASE + 600_000);
    let closed = farewell.conversation.expect("payload");
    assert_eq!(closed.open, None);
    assert_eq!(closed.lines, vec!["Farewell.".to_owned()]);
}

#[test]
fn a_topic_without_a_greeting_has_no_conversation() {
    let (runtime, actor, session, npc) = fixture(2);
    let outcome = NpcConversations::default().talk(
        &chat_of(session),
        &runtime,
        actor,
        session,
        &intent(npc, "trade"),
        at(BASE),
    );
    assert_eq!(outcome.disposition, NpcIntentDisposition::NoConversation);
    assert!(outcome.conversation.is_none());
}

#[test]
fn an_npc_out_of_range_is_not_in_range() {
    let (runtime, actor, session, npc) = fixture(TALK_RANGE_TILES + 1);
    let outcome = NpcConversations::default().talk(
        &chat_of(session),
        &runtime,
        actor,
        session,
        &intent(npc, "hello"),
        at(BASE),
    );
    assert_eq!(outcome.disposition, NpcIntentDisposition::NotInRange);
}

#[test]
fn a_stale_generation_is_stale_and_ends_the_conversation() {
    let (runtime, actor, session, npc) = fixture(2);
    let conversations = NpcConversations::default();
    let chat = chat_of(session);
    conversations.talk(
        &chat,
        &runtime,
        actor,
        session,
        &intent(npc, "hello"),
        at(BASE),
    );
    let stale = EntityRef {
        generation: npc.generation + 1,
        ..npc
    };
    let outcome = conversations.talk(
        &chat,
        &runtime,
        actor,
        session,
        &intent(stale, "job"),
        at(BASE + 1),
    );
    assert_eq!(outcome.disposition, NpcIntentDisposition::Stale);
    // The conversation was held with that NPC: it ends, with an empty domain 7 payload.
    assert_eq!(outcome.conversation, Some(NpcConversation::default()));
}

#[test]
fn the_fifth_intent_in_a_second_is_rate_limited_and_the_window_slides() {
    let (runtime, actor, session, npc) = fixture(2);
    let conversations = NpcConversations::default();
    let chat = chat_of(session);
    let say = |micros| {
        conversations
            .talk(
                &chat,
                &runtime,
                actor,
                session,
                &intent(npc, "hello"),
                at(micros),
            )
            .disposition
    };
    for index in 0..u64::from(MAX_TALK_INTENTS_PER_SECOND) {
        assert_eq!(say(BASE + index), NpcIntentDisposition::Ok);
    }
    assert_eq!(say(BASE + 10), NpcIntentDisposition::RateLimited);
    assert_eq!(
        say(BASE + RATE_WINDOW_MICROS + 10),
        NpcIntentDisposition::Ok
    );
}

#[test]
fn no_book_or_empty_text_is_rejected() {
    let (runtime, actor, session, npc) = fixture(2);
    let conversations = NpcConversations::default();
    let bare = ChatRuntime::default();
    bare.admit(session, "Aela", at(BASE));
    bare.set_npc_service(session);
    assert_eq!(
        conversations
            .talk(
                &bare,
                &runtime,
                actor,
                session,
                &intent(npc, "hello"),
                at(BASE)
            )
            .disposition,
        NpcIntentDisposition::Rejected
    );
    assert_eq!(
        conversations
            .talk(
                &chat_of(session),
                &runtime,
                actor,
                session,
                &intent(npc, ""),
                at(BASE + RATE_WINDOW_MICROS)
            )
            .disposition,
        NpcIntentDisposition::Rejected
    );
}

#[test]
fn a_chat_greeting_and_a_command_share_one_conversation() {
    let (runtime, actor, session, npc) = fixture(2);
    let chat = chat_of(session);
    let conversations = NpcConversations::default();
    // As if a chat `say` had greeted the NPC.
    let npc_actor = runtime.visible_entities().npcs[0].actor;
    chat.converse(session, |engaged| *engaged = Some(npc_actor))
        .expect("session");
    let topic = conversations.talk(
        &chat,
        &runtime,
        actor,
        session,
        &intent(npc, "job"),
        at(BASE + 300_000),
    );
    assert_eq!(topic.disposition, NpcIntentDisposition::Ok);
    let shown = conversations.follow(&chat, &runtime, session, None);
    let shown = shown.expect("payload").conversation.expect("conversation");
    assert_eq!(shown.open.map(|(n, _)| n), Some(npc));
}

#[test]
fn walking_out_of_range_closes_the_conversation_with_the_farewell() {
    let (runtime, _, session, npc) = fixture(TALK_RANGE_TILES + 1);
    let chat = chat_of(session);
    let conversations = NpcConversations::default();
    let npc_actor = runtime.visible_entities().npcs[0].actor;
    chat.converse(session, |engaged| *engaged = Some(npc_actor))
        .expect("session");
    let closed = conversations.follow(&chat, &runtime, session, Some(npc));
    let closed = closed.expect("payload").conversation.expect("conversation");
    assert_eq!(closed.open, None);
    assert_eq!(closed.lines, vec!["Farewell.".to_owned()]);
    assert!(chat.engaged(session).is_none());
}

#[test]
fn forgetting_a_session_drops_its_rate_window() {
    let (runtime, actor, session, npc) = fixture(2);
    let chat = chat_of(session);
    let conversations = NpcConversations::default();
    conversations.talk(
        &chat,
        &runtime,
        actor,
        session,
        &intent(npc, "hello"),
        at(BASE),
    );
    conversations.forget(session);
    assert!(conversations.sessions.lock().expect("lock").is_empty());
}

#[test]
fn a_malformed_intent_spends_the_rate_allowance() {
    let (runtime, actor, session, npc) = fixture(2);
    let chat = chat_of(session);
    let conversations = NpcConversations::default();
    let malformed = intent(npc, "");
    for _ in 0..MAX_TALK_INTENTS_PER_SECOND {
        let outcome = conversations.talk(&chat, &runtime, actor, session, &malformed, at(BASE));
        assert_eq!(outcome.disposition, NpcIntentDisposition::Rejected);
    }
    let outcome = conversations.talk(&chat, &runtime, actor, session, &malformed, at(BASE));
    assert_eq!(outcome.disposition, NpcIntentDisposition::RateLimited);
}

#[test]
fn a_placed_npc_without_a_talk_entry_is_silent() {
    let (runtime, actor, session, npc) = fixture(2);
    let chat = ChatRuntime::default();
    chat.admit(session, "Aela", at(BASE));
    chat.set_npc_service(session);
    chat.install_npc_talk(Arc::new(NpcTalkBook::default()));
    let outcome = NpcConversations::default().talk(
        &chat,
        &runtime,
        actor,
        session,
        &intent(npc, "hello"),
        at(BASE),
    );
    assert_eq!(outcome.disposition, NpcIntentDisposition::NoConversation);
    assert!(outcome.conversation.is_none());
}

#[test]
fn a_command_from_out_of_range_closes_with_the_farewell() {
    let (runtime, actor, session, npc) = fixture(TALK_RANGE_TILES + 1);
    let chat = chat_of(session);
    let npc_actor = runtime.visible_entities().npcs[0].actor;
    chat.converse(session, |engaged| *engaged = Some(npc_actor))
        .expect("session");
    let outcome = NpcConversations::default().talk(
        &chat,
        &runtime,
        actor,
        session,
        &intent(npc, "job"),
        at(BASE),
    );
    assert_eq!(outcome.disposition, NpcIntentDisposition::NotInRange);
    let closed = outcome.conversation.expect("payload");
    assert_eq!(closed.open, None);
    assert_eq!(closed.lines, vec!["Farewell.".to_owned()]);
    assert!(chat.engaged(session).is_none());
}

#[test]
fn an_unanswered_command_to_another_npc_keeps_the_current_conversation() {
    let (runtime, actor, session, npc) = fixture(2);
    let chat = chat_of(session);
    // Engaged with some other NPC than the one the command names.
    chat.converse(session, |engaged| *engaged = Some(actor))
        .expect("session");
    let outcome = NpcConversations::default().talk(
        &chat,
        &runtime,
        actor,
        session,
        &intent(npc, "job"),
        at(BASE),
    );
    assert_eq!(outcome.disposition, NpcIntentDisposition::Ok);
    assert!(outcome.conversation.is_none());
    assert_eq!(chat.engaged(session), Some(actor));
}

const SWORD: &str = "oteryn:item.tibia.sword";
const ROPE: &str = "oteryn:item.tibia.rope";

fn items() -> ItemDefinitionIndex {
    ItemDefinitionIndex::decode(
        &serde_json::to_vec(&serde_json::json!({
            "schema": crate::content::item_ref::ITEM_KEYS_SCHEMA,
            "records": [[ROPE, "definition-r1"], [SWORD, "definition-r1"]],
        }))
        .expect("json"),
    )
    .expect("index")
}

fn offer(
    key: &str,
    revision: &str,
    direction: ProjectV2ServiceOfferDirection,
    unit_price: u64,
    count: Option<u32>,
) -> ProjectV2ServiceOffer {
    ProjectV2ServiceOffer {
        item: ProjectV2DefinitionRef {
            family: ProjectV2Family::Item,
            key: key.to_owned(),
            revision: revision.to_owned(),
        },
        direction,
        unit_price,
        currency: None,
        count,
        sub_type: None,
        parity_pending: false,
    }
}

fn trader_chat(session: GameSessionId, offers: Vec<ProjectV2ServiceOffer>) -> ChatRuntime {
    let chat = ChatRuntime::default();
    chat.admit(session, "Aela", at(BASE));
    chat.set_npc_service(session);
    chat.install_npc_talk(Arc::new(NpcTalkBook::default().with(
        "oteryn:npc.alice",
        NpcTalkEntry::new("Alice", Some("Alice trades.")).with_offers(offers),
    )));
    chat
}

#[test]
fn offers_project_in_order_with_the_player_side_and_drop_what_does_not_resolve() {
    use ProjectV2ServiceOfferDirection::{BuyFromPlayer, SellToPlayer};
    let projected = project_offers(
        &[
            offer(SWORD, "definition-r1", SellToPlayer, 500, None),
            offer(ROPE, "definition-r1", BuyFromPlayer, 15, Some(2)),
            offer(
                "oteryn:item.tibia.unknown",
                "definition-r1",
                SellToPlayer,
                1,
                None,
            ),
            offer(ROPE, "definition-r9", SellToPlayer, 1, None),
            offer(
                ROPE,
                "definition-r1",
                SellToPlayer,
                u64::from(u32::MAX) + 1,
                None,
            ),
        ],
        &items(),
    );
    assert_eq!(
        projected,
        vec![
            NpcOffer {
                item_definition_ref: 2,
                side: NpcTradeSide::Buy,
                count: 1,
                unit_price: 500
            },
            NpcOffer {
                item_definition_ref: 1,
                side: NpcTradeSide::Sell,
                count: 2,
                unit_price: 15
            },
        ]
    );
}

fn source_npc_book() -> Arc<NpcTalkBook> {
    let catalogue = crate::content::NpcDataCatalogue::load(
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
        std::ffi::OsStr::new("world"),
        crate::content::npc_catalogue_preproduction_limits(),
    )
    .expect("NPC catalogue");
    Arc::new(NpcTalkBook::from_model(
        &catalogue.service_model_for_project().expect("NPC model"),
    ))
}

fn shop_index(ids: &[u32]) -> ItemDefinitionIndex {
    let mut records: Vec<_> = ids
        .iter()
        .map(|id| (format!("oteryn:item.tibia.i{id}"), "definition-r1"))
        .collect();
    records.sort_unstable();
    ItemDefinitionIndex::decode(
        &serde_json::to_vec(&serde_json::json!({
            "schema": crate::content::item_ref::ITEM_KEYS_SCHEMA,
            "records": records,
        }))
        .expect("json"),
    )
    .expect("index")
}

fn shown_items(window: &NpcTradeWindow, index: &ItemDefinitionIndex) -> Vec<u32> {
    let mut ids: Vec<_> = window
        .offers
        .iter()
        .map(|offer| {
            let (key, _) = index
                .definition_at(
                    offer
                        .item_definition_ref
                        .try_into()
                        .expect("nonzero reference"),
                )
                .expect("item reference");
            key.strip_prefix("oteryn:item.tibia.i")
                .expect("Tibia item key")
                .parse()
                .expect("numeric item id")
        })
        .collect();
    ids.sort_unstable();
    ids
}

#[test]
fn frodo_and_mordecai_trade_offers_reach_talk_in() {
    let book = source_npc_book();
    let index = shop_index(&[3577, 3180, 3165, 3174, 3152, 3177, 3178]);
    for (key, expected) in [
        ("oteryn:npc.frodo", &[3577][..]),
        (
            "oteryn:npc.mordecai",
            &[3152, 3165, 3174, 3177, 3178, 3180][..],
        ),
    ] {
        let (runtime, actor, session, npc) = fixture_for(2, key);
        let chat = chat_with(session, Arc::clone(&book));
        let conversations = NpcConversations::default();
        let say = |text, now| {
            conversations.talk_in(
                &chat,
                &runtime,
                actor,
                session,
                &intent(npc, text),
                at(now),
                Some(&index),
            )
        };
        let greeting = say("hi", BASE).conversation.expect("greeting");
        assert_eq!(greeting.open, Some((npc, NpcConversationState::Open)));
        let trade = say("trade", BASE + 1_000_000);
        let window = trade.window.expect("trade window");
        assert_eq!(window.open, Some((npc, book.catalogue_revision())));
        assert_eq!(shown_items(&window, &index), expected, "{key}");
        if key == "oteryn:npc.mordecai" {
            assert_eq!(
                trade.conversation.expect("full shop reply").lines,
                [
                    "Choose wisely! Or maybe you want to look only at {runes}, {wands}, {exercise weapons} and {others}."
                ]
            );
        }
    }
}

#[test]
fn trade_opens_with_unbound_category_reply_omitted() {
    let key = "oteryn:npc.alexander";
    let (runtime, actor, session, npc) = fixture_for(2, key);
    let book = source_npc_book();
    let entry = book.get(key).expect("Alexander");
    assert!(entry.send_trade().iter().any(|line| line.contains("<Get")));
    let chat = chat_with(session, Arc::clone(&book));
    let conversations = NpcConversations::default();
    let index = shop_index(&[3180]);
    let say = |text, now| {
        conversations.talk_in(
            &chat,
            &runtime,
            actor,
            session,
            &intent(npc, text),
            at(now),
            Some(&index),
        )
    };
    assert!(say("hi", BASE).conversation.is_some());
    let trade = say("trade", BASE + 1_000_000);
    let window = trade.window.expect("trade window");
    assert_eq!(window.open, Some((npc, book.catalogue_revision())));
    assert_eq!(shown_items(&window, &index), [3180]);
    assert!(
        trade
            .conversation
            .is_none_or(|reply| reply.lines.is_empty())
    );
}

#[test]
fn rashid_first_trade_opens_window_and_sends_authored_line() {
    let (runtime, actor, session, npc) = fixture_for(2, "oteryn:npc.rashid");
    let book = source_npc_book();
    let chat = chat_with(session, Arc::clone(&book));
    let index = shop_index(&[5917]);
    let conversations = NpcConversations::default();
    let say = |text, now| {
        assert!(
            conversations
                .rate_refusal(&chat, session, at(now))
                .is_none()
        );
        conversations.talk_admitted(
            &chat,
            &runtime,
            actor,
            session,
            &intent(npc, text),
            Some(&index),
            || true,
        )
    };

    let greeting = say("hi", BASE).conversation.expect("greeting");
    assert_eq!(greeting.open, Some((npc, NpcConversationState::Open)));
    let outcome = say("trade", BASE + 1_000_000);
    let window = outcome.window.expect("trade window");
    assert_eq!(window.open, Some((npc, book.catalogue_revision())));
    assert_eq!(shown_items(&window, &index), [5917]);
    let conversation = outcome.conversation.expect("trade conversation");
    assert_eq!(conversation.open, Some((npc, NpcConversationState::Open)));
    assert_eq!(
        conversation.lines,
        ["Take all the time you need to decide what you want!"]
    );
}

#[test]
fn frodo_phrase_keywords_reach_talk_in() {
    let (runtime, actor, session, npc) = fixture_for(2, "oteryn:npc.frodo");
    let chat = chat_with(session, source_npc_book());
    let conversations = NpcConversations::default();
    let say = |text, now| {
        conversations.talk_in(
            &chat,
            &runtime,
            actor,
            session,
            &intent(npc, text),
            at(now),
            None,
        )
    };
    assert!(say("hi", BASE).conversation.is_some());
    for (offset, text, reply) in [
        (
            1,
            "royal archives",
            "Oh, the Royal Archives are in Rain Castle!",
        ),
        (
            2,
            "one eyed stranger",
            "Yes, I remember him. His name was Berfasmur.",
        ),
    ] {
        let conversation = say(text, BASE + offset * 1_000_000)
            .conversation
            .expect(text);
        assert_eq!(conversation.lines, [reply]);
    }
}

#[test]
fn frodo_authored_keyword_preempts_farewell_and_trade() {
    let (runtime, actor, session, npc) = fixture_for(2, "oteryn:npc.frodo");
    let chat = chat_with(session, source_npc_book());
    let conversations = NpcConversations::default();
    let index = shop_index(&[3577]);
    let say = |text, now| {
        conversations.talk_in(
            &chat,
            &runtime,
            actor,
            session,
            &intent(npc, text),
            at(now),
            Some(&index),
        )
    };
    assert!(say("hi", BASE).conversation.is_some());
    for (offset, text) in [(1, "news bye"), (2, "news trade")] {
        let outcome = say(text, BASE + offset * 1_000_000);
        let conversation = outcome.conversation.expect(text);
        assert_eq!(conversation.open, Some((npc, NpcConversationState::Open)));
        assert_eq!(
            conversation.lines,
            [
                "Some travelers from Edron told about a great treasure guarded by cruel demons in the dungeons there."
            ]
        );
        assert!(outcome.window.is_none(), "{text}");
    }
}

#[test]
fn mordecai_categories_open_only_the_selected_offers() {
    let (runtime, actor, session, npc) = fixture_for(2, "oteryn:npc.mordecai");
    let book = source_npc_book();
    let chat = chat_with(session, Arc::clone(&book));
    let conversations = NpcConversations::default();
    let index = shop_index(&[3074, 3180]);
    let say = |text, now| {
        conversations.talk_in(
            &chat,
            &runtime,
            actor,
            session,
            &intent(npc, text),
            at(now),
            Some(&index),
        )
    };
    assert!(say("hi", BASE).conversation.is_some());
    for (offset, category, expected, alternatives) in [
        (
            1,
            "runes",
            &[3180][..],
            "{wands} or {exercise weapons} or {others}",
        ),
        (
            2,
            "Wands",
            &[3074][..],
            "{runes} or {exercise weapons} or {others}",
        ),
        (
            3,
            "exercise weapons",
            &[][..],
            "{runes} or {wands} or {others}",
        ),
        (
            4,
            "others",
            &[][..],
            "{runes} or {wands} or {exercise weapons}",
        ),
    ] {
        let outcome = say(category, BASE + offset * 1_000_000);
        let conversation = outcome.conversation.expect("category reply");
        assert_eq!(
            conversation.lines,
            [format!(
                "Of course, just browse through my wares. You can also look at {alternatives}."
            )]
        );
        let window = outcome.window.expect("category window");
        assert_eq!(window.open, Some((npc, book.catalogue_revision())));
        assert_eq!(shown_items(&window, &index), expected, "{category}");
        if category == "runes" {
            let refusal = conversations
                .trade_in(
                    &chat,
                    &runtime,
                    actor,
                    session,
                    &trade(npc, 0),
                    Some(&index),
                )
                .expect_err("stale trade");
            assert_eq!(refusal.disposition, NpcIntentDisposition::Stale);
            assert_eq!(refusal.update.window, Some(window));
        }
    }
}

#[test]
fn trade_opens_the_window_for_the_speaker_and_a_farewell_closes_it() {
    let (runtime, actor, session, npc) = fixture(2);
    let conversations = NpcConversations::default();
    let chat = trader_chat(
        session,
        vec![offer(
            SWORD,
            "definition-r1",
            ProjectV2ServiceOfferDirection::SellToPlayer,
            500,
            None,
        )],
    );
    let index = items();
    let say = |text: &str, micros| {
        conversations.talk_in(
            &chat,
            &runtime,
            actor,
            session,
            &intent(npc, text),
            at(micros),
            Some(&index),
        )
    };
    assert!(say("hello", BASE).window.is_none());
    let opened = say("trade", BASE + 300_000).window.expect("window");
    assert_eq!(
        opened.open,
        Some((npc, chat.npc_talk().expect("book").catalogue_revision()))
    );
    assert_eq!(opened.offers.len(), 1);
    assert!(say("job", BASE + 600_000).window.is_none());
    let closed = say("bye", BASE + 900_000).window.expect("closed");
    assert_eq!(closed, NpcTradeWindow::default());
}

#[test]
fn no_window_without_offers_or_a_pinned_index() {
    let (runtime, actor, session, npc) = fixture(2);
    let conversations = NpcConversations::default();
    let index = items();
    let bare = trader_chat(session, Vec::new());
    conversations.talk_in(
        &bare,
        &runtime,
        actor,
        session,
        &intent(npc, "hello"),
        at(BASE),
        Some(&index),
    );
    let outcome = conversations.talk_in(
        &bare,
        &runtime,
        actor,
        session,
        &intent(npc, "trade"),
        at(BASE + 300_000),
        Some(&index),
    );
    assert!(outcome.window.is_none());
    let stocked = trader_chat(
        session,
        vec![offer(
            SWORD,
            "definition-r1",
            ProjectV2ServiceOfferDirection::SellToPlayer,
            500,
            None,
        )],
    );
    let other = NpcConversations::default();
    other.talk_in(
        &stocked,
        &runtime,
        actor,
        session,
        &intent(npc, "hello"),
        at(BASE),
        None,
    );
    let outcome = other.talk_in(
        &stocked,
        &runtime,
        actor,
        session,
        &intent(npc, "trade"),
        at(BASE + 300_000),
        None,
    );
    assert!(outcome.window.is_none());
}

#[test]
fn walking_away_closes_the_window_with_the_conversation() {
    let (runtime, actor, session, npc) = fixture(2);
    let conversations = NpcConversations::default();
    let chat = trader_chat(
        session,
        vec![offer(
            SWORD,
            "definition-r1",
            ProjectV2ServiceOfferDirection::SellToPlayer,
            500,
            None,
        )],
    );
    let index = items();
    for (text, micros) in [("hello", BASE), ("trade", BASE + 300_000)] {
        conversations.talk_in(
            &chat,
            &runtime,
            actor,
            session,
            &intent(npc, text),
            at(micros),
            Some(&index),
        );
    }
    // The follow tick sees the conversation intact, so nothing changes.
    assert!(
        conversations
            .follow(&chat, &runtime, session, Some(npc))
            .is_none()
    );
    chat.end_engagement(session, runtime.visible_entities().npcs[0].actor);
    let update = conversations
        .follow(&chat, &runtime, session, Some(npc))
        .expect("update");
    assert_eq!(update.window, Some(NpcTradeWindow::default()));
    assert!(
        conversations
            .follow(&chat, &runtime, session, None)
            .is_none()
    );
}

/// A conversation with the trader, its window open on `offers`.
fn trading(
    offers: Vec<ProjectV2ServiceOffer>,
) -> (
    ChannelRuntimeV1,
    ExactActorRef,
    GameSessionId,
    EntityRef,
    ChatRuntime,
    NpcConversations,
) {
    let (runtime, actor, session, npc) = fixture(2);
    let conversations = NpcConversations::default();
    let chat = trader_chat(session, offers);
    let index = items();
    for (text, micros) in [("hello", BASE), ("trade", BASE + 300_000)] {
        conversations.talk_in(
            &chat,
            &runtime,
            actor,
            session,
            &intent(npc, text),
            at(micros),
            Some(&index),
        );
    }
    (runtime, actor, session, npc, chat, conversations)
}

fn stock() -> Vec<ProjectV2ServiceOffer> {
    use ProjectV2ServiceOfferDirection::{BuyFromPlayer, SellToPlayer};
    vec![
        // Does not resolve, so it is not shown and does not take an index.
        offer(ROPE, "definition-r9", SellToPlayer, 1, None),
        offer(SWORD, "definition-r1", SellToPlayer, 500, None),
        offer(ROPE, "definition-r1", BuyFromPlayer, 15, Some(2)),
    ]
}

fn trade(npc_actor: EntityRef, revision: u64) -> NpcTradeIntent {
    NpcTradeIntent {
        npc_actor,
        catalogue_revision: revision,
        offer_index: 1,
        side: NpcTradeSide::Sell,
        quantity: 3,
        expected_unit_price: 15,
    }
}

#[test]
fn a_trade_intent_names_the_projected_offer_of_the_server_catalogue() {
    let (runtime, actor, session, npc, chat, conversations) = trading(stock());
    let revision = chat.npc_talk().expect("book").catalogue_revision();
    let index = items();
    let offer = conversations
        .trade_in(
            &chat,
            &runtime,
            actor,
            session,
            &trade(npc, revision),
            Some(&index),
        )
        .unwrap_or_else(|_| panic!("offer"));
    assert_eq!(
        offer,
        NpcTradeOffer {
            sub_type: None,
            npc_key: "oteryn:npc.alice".to_owned(),
            catalogue_revision: revision,
            offer_index: 1,
            side: NpcTradeSide::Sell,
            quantity: 3,
            count: 2,
            unit_price: 15,
            item_key: ROPE.to_owned(),
            item_revision: "definition-r1".to_owned(),
        }
    );
}

const SUNDAY_SAVE: i64 = 1_795_942_800_000; // 2026-11-29, 09:00 UTC, 10:00 of the World's clock
const HOUR_MS: i64 = 3_600_000;

/// Alice trades on Sundays from 18 to 20.
fn sunday_shop(conversations: &NpcConversations) {
    use crate::content::npc_catalogue::shop_hours::{Hours, ShopHours, Weekday};
    conversations
        .fixture_shop_hours
        .set(ShopHours {
            npc: "oteryn:npc.alice".into(),
            days: vec![Weekday::Sunday],
            hours: Some(Hours {
                from: 18,
                until: 20,
            }),
            closed: Some("The exhibition is closed.".into()),
            sources: vec!["fixture".into()],
        })
        .expect("hours");
}

fn set_clock(conversations: &NpcConversations, unix_ms: i64) {
    conversations
        .test_rashid_utc_ms
        .store(unix_ms, std::sync::atomic::Ordering::Relaxed);
}

#[test]
fn a_shop_opens_its_window_only_within_its_hours() {
    let (runtime, actor, session, npc) = fixture(2);
    let chat = trader_chat(session, stock());
    let conversations = NpcConversations::default();
    sunday_shop(&conversations);
    let index = items();
    let say = |text, micros| {
        conversations.talk_in(
            &chat,
            &runtime,
            actor,
            session,
            &intent(npc, text),
            at(micros),
            Some(&index),
        )
    };
    set_clock(&conversations, SUNDAY_SAVE);
    assert!(say("hello", BASE).conversation.is_some());
    for (step, (clock, open)) in [
        (SUNDAY_SAVE + 8 * HOUR_MS - 1, false),
        (SUNDAY_SAVE + 8 * HOUR_MS, true),
        (SUNDAY_SAVE + 10 * HOUR_MS - 1, true),
        (SUNDAY_SAVE + 10 * HOUR_MS, false),
        (SUNDAY_SAVE + 32 * HOUR_MS, false),
    ]
    .into_iter()
    .enumerate()
    {
        set_clock(&conversations, clock);
        let step = u64::try_from(step).expect("step") + 1;
        let answer = say("trade", BASE + step * 1_000_000);
        assert_eq!(answer.disposition, NpcIntentDisposition::Ok);
        let shown = answer.window.is_some_and(|window| window.open.is_some());
        assert_eq!(shown, open, "{clock}");
        let refused = answer
            .conversation
            .is_some_and(|reply| reply.lines == ["The exhibition is closed."]);
        assert_eq!(refused, !open, "{clock}");
    }
}

#[test]
fn a_shop_that_closes_while_trading_refuses_the_trade_and_its_window() {
    let (runtime, actor, session, npc, chat, conversations) = trading(stock());
    sunday_shop(&conversations);
    let index = items();
    let revision = chat.npc_talk().expect("book").catalogue_revision();
    let deal = || {
        conversations.trade_in(
            &chat,
            &runtime,
            actor,
            session,
            &trade(npc, revision),
            Some(&index),
        )
    };
    set_clock(&conversations, SUNDAY_SAVE + 10 * HOUR_MS - 1);
    assert!(deal().is_ok());
    set_clock(&conversations, SUNDAY_SAVE + 10 * HOUR_MS);
    let Err(refusal) = deal() else {
        panic!("the shop is closed");
    };
    assert_eq!(refusal.disposition, NpcIntentDisposition::Rejected);
    assert_eq!(refusal.update.window, Some(NpcTradeWindow::default()));
    let reply = refusal.update.conversation.expect("answer");
    assert_eq!(reply.lines, ["The exhibition is closed."]);
    // The window is gone, so the next hour brings nothing back by itself.
    set_clock(&conversations, SUNDAY_SAVE + 8 * HOUR_MS);
    assert!(deal().is_err());
}

#[test]
fn a_mismatched_trade_intent_is_stale_and_re_projects_the_window() {
    let (runtime, actor, session, npc, chat, conversations) = trading(stock());
    let revision = chat.npc_talk().expect("book").catalogue_revision();
    let index = items();
    let shown = conversations
        .talk_in(
            &chat,
            &runtime,
            actor,
            session,
            &intent(npc, "trade"),
            at(BASE + 600_000),
            Some(&index),
        )
        .window
        .expect("window");
    for wrong in [
        NpcTradeIntent {
            catalogue_revision: revision + 1,
            ..trade(npc, revision)
        },
        NpcTradeIntent {
            offer_index: 2,
            ..trade(npc, revision)
        },
        NpcTradeIntent {
            side: NpcTradeSide::Buy,
            ..trade(npc, revision)
        },
        NpcTradeIntent {
            expected_unit_price: 14,
            ..trade(npc, revision)
        },
    ] {
        let Err(refusal) =
            conversations.trade_in(&chat, &runtime, actor, session, &wrong, Some(&index))
        else {
            panic!("{wrong:?} is refused");
        };
        assert_eq!(refusal.disposition, NpcIntentDisposition::Stale);
        assert!(refusal.update.conversation.is_none());
        assert_eq!(refusal.update.window.as_ref(), Some(&shown), "{wrong:?}");
    }
    for quantity in [0, 101] {
        let wrong = NpcTradeIntent {
            quantity,
            ..trade(npc, revision)
        };
        let Err(refusal) =
            conversations.trade_in(&chat, &runtime, actor, session, &wrong, Some(&index))
        else {
            panic!("{wrong:?} is refused");
        };
        assert_eq!(refusal.disposition, NpcIntentDisposition::Rejected);
        assert!(refusal.update.window.is_none());
    }
}

#[test]
fn subtype_is_preserved_for_the_item_owner_and_foreign_currency_is_rejected() {
    use ProjectV2ServiceOfferDirection::SellToPlayer;
    let mut fluid = offer(SWORD, "definition-r1", SellToPlayer, 500, None);
    fluid.sub_type = Some(1);
    let mut foreign = offer(SWORD, "definition-r1", SellToPlayer, 500, None);
    foreign.currency = Some(foreign.item.clone());
    for (odd, subtype) in [(fluid, Some(1)), (foreign, None)] {
        let (runtime, actor, session, npc, chat, conversations) = trading(vec![odd]);
        let revision = chat.npc_talk().expect("book").catalogue_revision();
        let intent = NpcTradeIntent {
            offer_index: 0,
            side: NpcTradeSide::Buy,
            quantity: 1,
            expected_unit_price: 500,
            ..trade(npc, revision)
        };
        let resolved =
            conversations.trade_in(&chat, &runtime, actor, session, &intent, Some(&items()));
        if let Some(subtype) = subtype {
            let Ok(selected) = resolved else {
                panic!("subtype must reach native Item policy validation");
            };
            assert_eq!(selected.sub_type, Some(subtype));
            assert_eq!(selected.quantity, 1);
            assert_eq!(selected.item_key, SWORD);
        } else {
            let Err(refusal) = resolved else {
                panic!("foreign currency must remain refused");
            };
            assert_eq!(refusal.disposition, NpcIntentDisposition::Rejected);
        }
    }
}

#[test]
fn a_retained_item_currency_quote_cannot_resolve_as_gold() {
    use ProjectV2ServiceOfferDirection::BuyFromPlayer;
    let gold = offer(ROPE, "definition-r1", BuyFromPlayer, 15, Some(2));
    let mut tokens = gold.clone();
    tokens.currency = Some(offer(SWORD, "definition-r1", BuyFromPlayer, 1, None).item);
    let (runtime, actor, session, npc, chat, conversations) =
        trading(vec![tokens.clone(), gold.clone()]);
    {
        let mut sessions = conversations.sessions.lock().expect("session states");
        let state = sessions.get_mut(&session).expect("trade session");
        assert_eq!(state.window_offers, vec![gold.clone()]);
        state.window_offers = vec![tokens, gold];
    }

    let revision = chat.npc_talk().expect("book").catalogue_revision();
    let intent = NpcTradeIntent {
        offer_index: 0,
        side: NpcTradeSide::Sell,
        expected_unit_price: 15,
        ..trade(npc, revision)
    };
    let result = conversations.trade_in(&chat, &runtime, actor, session, &intent, Some(&items()));
    assert!(matches!(result, Err(step) if step.disposition == NpcIntentDisposition::Rejected));
}

#[test]
fn a_trade_intent_needs_the_conversation_its_window_and_the_npc_in_range() {
    let (runtime, actor, session, npc, chat, conversations) = trading(stock());
    let revision = chat.npc_talk().expect("book").catalogue_revision();
    let index = items();
    let refused = |chat: &ChatRuntime,
                   runtime: &ChannelRuntimeV1,
                   conversations: &NpcConversations,
                   intent: NpcTradeIntent| {
        match conversations.trade_in(chat, runtime, actor, session, &intent, Some(&index)) {
            Ok(_) => panic!("{intent:?} is refused"),
            Err(refusal) => refusal,
        }
    };
    let stale = refused(
        &chat,
        &runtime,
        &conversations,
        trade(
            EntityRef {
                generation: npc.generation + 1,
                ..npc
            },
            revision,
        ),
    );
    assert_eq!(stale.disposition, NpcIntentDisposition::Stale);

    // A conversation without the window: nothing to re-project.
    let talking = NpcConversations::default();
    talking.talk_in(
        &chat,
        &runtime,
        actor,
        session,
        &intent(npc, "hello"),
        at(BASE),
        Some(&index),
    );
    let closed = refused(&chat, &runtime, &talking, trade(npc, revision));
    assert_eq!(closed.disposition, NpcIntentDisposition::Rejected);
    assert!(closed.update.window.is_none());

    chat.end_engagement(session, runtime.visible_entities().npcs[0].actor);
    let ended = refused(&chat, &runtime, &conversations, trade(npc, revision));
    assert_eq!(ended.disposition, NpcIntentDisposition::NoConversation);

    // Held with an NPC five tiles away.
    let (far_runtime, far_actor, far_session, far_npc) = fixture(5);
    let far_chat = trader_chat(far_session, stock());
    let placed = far_runtime.visible_entities().npcs[0].actor;
    far_chat.converse(far_session, |engaged| *engaged = Some(placed));
    let far = match NpcConversations::default().trade_in(
        &far_chat,
        &far_runtime,
        far_actor,
        far_session,
        &trade(far_npc, revision),
        Some(&index),
    ) {
        Ok(_) => panic!("out of range"),
        Err(refusal) => refusal,
    };
    assert_eq!(far.disposition, NpcIntentDisposition::NotInRange);
}

#[test]
fn a_move_closes_only_beyond_talk_range_and_the_follow_carries_the_walk_away_line() {
    let (runtime, _, session, _) = fixture(TALK_RANGE_TILES);
    let chat = chat_of(session);
    let npc_actor = runtime.visible_entities().npcs[0].actor;
    chat.converse(session, |engaged| *engaged = Some(npc_actor))
        .expect("session");
    assert!(!chat.close_out_of_range(&runtime, session));
    assert_eq!(chat.engaged(session), Some(npc_actor));

    let (runtime, _, session, npc_far) = fixture(TALK_RANGE_TILES + 1);
    let chat = chat_of(session);
    let far_actor = runtime.visible_entities().npcs[0].actor;
    chat.converse(session, |engaged| *engaged = Some(far_actor))
        .expect("session");
    assert!(chat.close_out_of_range(&runtime, session));
    assert!(chat.engaged(session).is_none());
    // Closed already: a second check changes nothing.
    assert!(!chat.close_out_of_range(&runtime, session));
    let closed = NpcConversations::default()
        .follow(&chat, &runtime, session, Some(npc_far))
        .expect("payload")
        .conversation
        .expect("conversation");
    assert_eq!(closed.open, None);
    assert_eq!(closed.lines, vec!["Farewell.".to_owned()]);
}

#[test]
fn quest_source_walkaway_uses_its_own_text_and_the_admitted_player_name() {
    let catalogue = crate::content::NpcDataCatalogue::load(
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
        std::ffi::OsStr::new("world"),
        crate::content::npc_catalogue_preproduction_limits(),
    )
    .expect("NPC catalogue");
    let book = Arc::new(NpcTalkBook::from_model(
        &catalogue.service_model_for_project().expect("NPC model"),
    ));
    for (key, expected) in [
        (
            "oteryn:npc.the_queen_of_the_banshees",
            "Yes, flee from death. But know it shall be always one step behind you.",
        ),
        ("oteryn:npc.taegen", "May enlightenment be your path, Aela."),
        ("oteryn:npc.mordecai", "Ah, the impetuosity of youth."),
    ] {
        let (runtime, _, session, npc) = fixture_for(TALK_RANGE_TILES + 1, key);
        let chat = ChatRuntime::default();
        chat.admit(session, "Aela", at(BASE));
        chat.set_npc_service(session);
        chat.install_npc_talk(Arc::clone(&book));
        let actor = runtime.visible_entities().npcs[0].actor;
        chat.converse(session, |engaged| *engaged = Some(actor))
            .expect("open conversation before moving");
        let conversations = NpcConversations::default();
        let closed = conversations
            .follow(&chat, &runtime, session, Some(npc))
            .expect("closed update")
            .conversation
            .expect("conversation");
        assert_eq!(closed.open, None);
        assert_eq!(closed.lines, vec![expected.to_owned()]);
        assert!(
            conversations
                .follow(&chat, &runtime, session, None)
                .is_none()
        );
    }
}

#[test]
fn the_newest_customer_is_the_tail_of_the_queue() {
    let (runtime, _, first, _) = fixture(2);
    let npc_actor = runtime.visible_entities().npcs[0].actor;
    let chat = chat_of(first);
    let (_, _, second) = runtime_with_capacity(0x72, 3);
    chat.admit(second, "Bren", at(BASE));
    chat.set_npc_service(second);
    assert_eq!(chat.newest_customer(npc_actor), None);
    for session in [first, second] {
        chat.converse(session, |engaged| *engaged = Some(npc_actor))
            .expect("session");
    }
    assert_eq!(chat.newest_customer(npc_actor), Some(second));
    // A topic in an open conversation does not move the customer to the tail.
    chat.converse(first, |engaged| *engaged = Some(npc_actor))
        .expect("session");
    assert_eq!(chat.newest_customer(npc_actor), Some(second));
    // The tail leaves: the NPC faces the remaining customer.
    assert!(chat.end_engagement(second, npc_actor));
    assert_eq!(chat.newest_customer(npc_actor), Some(first));
    // Joining again puts it at the tail.
    chat.converse(second, |engaged| *engaged = Some(npc_actor))
        .expect("session");
    assert_eq!(chat.newest_customer(npc_actor), Some(second));
}

#[test]
fn a_walk_away_line_is_sent_even_when_the_conversation_was_never_shown() {
    let (runtime, _, session, _) = fixture(TALK_RANGE_TILES + 1);
    let chat = chat_of(session);
    let conversations = NpcConversations::default();
    let npc_actor = runtime.visible_entities().npcs[0].actor;
    // A chat greeting opened it; the player walked away before the first follow tick.
    chat.converse(session, |engaged| *engaged = Some(npc_actor))
        .expect("session");
    assert!(chat.close_out_of_range(&runtime, session));
    let closed = conversations
        .follow(&chat, &runtime, session, None)
        .expect("payload")
        .conversation
        .expect("conversation");
    assert_eq!(closed.open, None);
    assert_eq!(closed.lines, vec!["Farewell.".to_owned()]);
    assert!(
        conversations
            .follow(&chat, &runtime, session, None)
            .is_none()
    );
}

#[test]
fn every_walk_away_line_since_the_last_payload_is_kept() {
    let (runtime, _, session, _) = fixture(TALK_RANGE_TILES + 1);
    let chat = chat_of(session);
    let npc_actor = runtime.visible_entities().npcs[0].actor;
    // Two conversations close before the follow tick drains the first walk-away line.
    for _ in 0..2 {
        chat.converse(session, |engaged| *engaged = Some(npc_actor))
            .expect("session");
        assert!(chat.close_out_of_range(&runtime, session));
    }
    let closed = NpcConversations::default()
        .follow(&chat, &runtime, session, None)
        .expect("payload")
        .conversation
        .expect("conversation");
    assert_eq!(closed.open, None);
    assert_eq!(closed.lines, vec!["Farewell.".to_owned(); 2]);
    assert!(chat.take_walked_away(session).is_empty());
}

#[test]
fn an_earlier_walk_away_line_keeps_the_window_of_the_current_conversation() {
    let (runtime, _, session, npc, chat, conversations) = trading(stock());
    // An earlier conversation closed out of range before the follow tick drained its line.
    chat.push_walked_away(session, "Good bye.");
    let closed = conversations
        .follow(&chat, &runtime, session, Some(npc))
        .expect("payload");
    assert_eq!(
        closed.conversation.expect("conversation").lines,
        vec!["Good bye.".to_owned()]
    );
    assert!(closed.window.is_none());
    // The current conversation shows again on the next tick, its window still held: ending it
    // closes that window.
    let reopened = conversations
        .follow(&chat, &runtime, session, None)
        .expect("payload");
    assert!(reopened.window.is_none());
    chat.end_engagement(session, runtime.visible_entities().npcs[0].actor);
    let ended = conversations
        .follow(&chat, &runtime, session, Some(npc))
        .expect("update");
    assert_eq!(ended.window, Some(NpcTradeWindow::default()));
}

#[test]
fn albinius_and_telas_do_not_show_locked_source_offers() {
    let catalogue = crate::content::NpcDataCatalogue::load(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content"),
        std::ffi::OsStr::new("world"),
        crate::content::npc_catalogue_preproduction_limits(),
    )
    .expect("committed NPC catalogue");
    let model = catalogue
        .service_model_for_project()
        .expect("service model");
    // The node admits both shops through their native quest callers.
    let book = Arc::new(NpcTalkBook::from_model_with_native_quests(
        &model,
        &["oteryn:npc.albinius", "oteryn:npc.telas"],
    ));
    let mut locked_quotes = Vec::new();
    for (key, item, price, direction) in [
        (
            "oteryn:npc.albinius",
            51443,
            30000,
            crate::content::ProjectV2ServiceOfferDirection::SellToPlayer,
        ),
        (
            "oteryn:npc.albinius",
            51442,
            25000,
            crate::content::ProjectV2ServiceOfferDirection::SellToPlayer,
        ),
        (
            "oteryn:npc.telas",
            8775,
            500,
            crate::content::ProjectV2ServiceOfferDirection::BuyFromPlayer,
        ),
    ] {
        let item_key = format!("oteryn:item.tibia.i{item}");
        assert!(
            book.get(key)
                .expect("shop NPC")
                .offers()
                .iter()
                .any(|offer| {
                    offer.item.key == item_key
                        && offer.unit_price == price
                        && offer.direction == direction
                })
        );
        let index = ItemDefinitionIndex::decode(
            &serde_json::to_vec(&serde_json::json!({
                "schema": crate::content::item_ref::ITEM_KEYS_SCHEMA,
                "records": [[item_key, "definition-r1"]],
            }))
            .expect("item index JSON"),
        )
        .expect("item index");
        let (runtime, actor, session, npc) = fixture_for(2, key);
        let chat = chat_with(session, Arc::clone(&book));
        let conversations = NpcConversations::default();
        assert_eq!(
            conversations
                .talk_in(
                    &chat,
                    &runtime,
                    actor,
                    session,
                    &intent(npc, "hi"),
                    at(BASE),
                    Some(&index)
                )
                .disposition,
            NpcIntentDisposition::Ok
        );
        let reply = conversations.talk_in(
            &chat,
            &runtime,
            actor,
            session,
            &intent(npc, "trade"),
            at(BASE + 300_000),
            Some(&index),
        );
        if reply.window.and_then(|window| window.open).is_some() {
            locked_quotes.push((key, item));
        }
    }
    assert!(locked_quotes.is_empty(), "locked quotes: {locked_quotes:?}");
}

// Exact player-side prices from Canary 47dfd51f, npc/cael.lua and data/scripts/lib/shops.lua.
fn assert_cr1_shop(key: &str, prices: &str, side: NpcTradeSide) {
    let expected: Vec<(u32, u32)> = prices
        .lines()
        .map(|line| {
            let (item, price) = line.split_once(' ').expect("item price");
            (item.parse().expect("item"), price.parse().expect("price"))
        })
        .collect();
    let catalogue = crate::content::NpcDataCatalogue::load(
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
        std::ffi::OsStr::new("world"),
        crate::content::npc_catalogue_preproduction_limits(),
    )
    .expect("NPC catalogue");
    let service = key.replace(":npc.", ":service.trade.");
    assert!(
        catalogue.records().any(|(reference, declaration)| {
            reference.key == key
                && matches!(declaration, crate::content::ProjectV2Declaration::Npc { services, .. }
            if services.iter().any(|r| r.key == service))
        }),
        "missing authored shop for {key}"
    );
    let book = Arc::new(NpcTalkBook::from_model(
        &catalogue.service_model_for_project().expect("NPC model"),
    ));
    assert!(!book.get(key).expect("NPC").send_trade().is_empty());
    let index = shop_index(&expected.iter().map(|pair| pair.0).collect::<Vec<_>>());
    let (runtime, actor, session, npc) = fixture_for(2, key);
    let chat = chat_with(session, Arc::clone(&book));
    let conversations = NpcConversations::default();
    let say = |text, now| {
        conversations.talk_in(
            &chat,
            &runtime,
            actor,
            session,
            &intent(npc, text),
            at(now),
            Some(&index),
        )
    };
    say("hi", BASE).conversation.expect("greeting");
    if key == "oteryn:npc.cael" {
        use crate::content::npc_catalogue::quest_shops;
        let shop = quest_shops::shops()
            .expect("quest shops")
            .iter()
            .find(|s| s.npc == key)
            .expect("Cael");
        let visible = shop
            .offers
            .iter()
            .filter(|offer| quest_shops::eligible(offer, |_| Some(12)))
            .map(|offer| {
                (
                    key.to_owned(),
                    quest_shop::protected_offer_id(
                        &offer.item,
                        offer.unit_price,
                        offer.count.unwrap_or(1),
                    ),
                    offer.direction,
                )
            })
            .collect();
        conversations.refresh_quest_shop_context(session, visible);
    }
    let window = say("trade", BASE + 1_000_000).window.expect("trade window");
    assert_eq!(book.get(key).expect("NPC").offers().len(), expected.len());
    assert_eq!(window.open, Some((npc, book.catalogue_revision())));
    let mut actual = Vec::new();
    for offer in window.offers {
        assert_eq!(offer.side, side);
        let (key, _) = index
            .definition_at(offer.item_definition_ref.try_into().expect("reference"))
            .expect("item");
        actual.push((
            key.strip_prefix("oteryn:item.tibia.i")
                .expect("key")
                .parse::<u32>()
                .expect("id"),
            offer.unit_price,
        ));
    }
    actual.sort_unstable();
    assert_eq!(actual.len(), expected.len());
    assert_eq!(actual, expected);
}
// Cael sells only the instruments. The dragon statue and throne kits come from the red lantern
// and red cloth exchanges in content/quests/npc-callbacks/m39-stories.json.
#[test]
fn cr1_cael_send_trade() {
    assert_cr1_shop(
        "oteryn:npc.cael",
        include_str!("cr1/cael"),
        NpcTradeSide::Buy,
    );
}
// q115 train 2 recount: Crystal 201189f8 sells no exercise wraps 50293-50295 at
// Battlemart (w4_content.py CRYSTAL_ABSENT_OFFERS), so the fixture lists 128 offers.
#[test]
fn cr1_battlemart_send_trade() {
    assert_cr1_shop(
        "oteryn:npc.battlemart",
        include_str!("cr1/battlemart"),
        NpcTradeSide::Buy,
    );
}
#[test]
fn cr1_lootmonger_send_trade() {
    assert_cr1_shop(
        "oteryn:npc.the_lootmonger",
        include_str!("cr1/the_lootmonger"),
        NpcTradeSide::Sell,
    );
}

#[path = "npc_command/crowded_talk_tests.rs"]
mod crowded_talk_tests;

#[test]
fn only_a_paid_bank_visit_moves_the_balance() {
    use crate::durability::bank::{BankOperationKind, BankResult};
    use oteryn_gameplay_quests::quest::quest_scripts::BalanceMove;
    for (kind, moved) in [
        (BankOperationKind::Deposit, BalanceMove::Raised),
        (BankOperationKind::Withdraw, BalanceMove::Lowered),
        (BankOperationKind::Transfer, BalanceMove::Lowered),
    ] {
        assert_eq!(balance_move(kind, BankResult::Ok), Some(moved));
        assert_eq!(balance_move(kind, BankResult::InsufficientBalance), None);
    }
}

#[test]
fn an_npc_faces_its_newest_customer_and_turns_back_when_that_one_leaves() {
    use crate::foundation::MovementLocalPosition;
    use oteryn_gameplay_dispatch_core::gameplay_transport::world_spatial::shown_direction;
    use oteryn_protocol_oteryn::world_spatial::StepDirection;

    let (mut runtime, first_actor, first, _) = fixture(2);
    let npc = runtime.visible_entities().npcs[0];
    let spot = npc.position;
    let mut tag = first.as_bytes().to_owned();
    tag[15] = 0x73;
    let second = GameSessionId::decode(&tag).expect("session");
    let reservation = runtime.reserve_fresh_session(second).expect("reserve");
    let second_actor = runtime.commit_fresh_session(reservation).expect("commit");
    runtime
        .initialize_pinned_test_position(
            second_actor,
            MovementLocalPosition {
                y: spot.y - 2,
                ..spot
            },
        )
        .expect("position");
    let chat = chat_of(first);
    chat.admit(second, "Bren", at(BASE));
    chat.set_npc_service(second);

    // Nobody talks to it: it keeps its placed direction.
    chat.face_newest_customer(&mut runtime, first);
    assert_eq!(shown_direction(&runtime, npc.actor), StepDirection::South);

    chat.converse(first, |engaged| *engaged = Some(npc.actor))
        .expect("session");
    chat.face_newest_customer(&mut runtime, first);
    assert_eq!(shown_direction(&runtime, npc.actor), StepDirection::West);
    // Observers are sent an entity again when its revision changes.
    let turned = runtime.visible_entities().npcs[0];
    assert_eq!(turned.revision, npc.revision + 1);
    assert_eq!(turned.position, spot);
    chat.face_newest_customer(&mut runtime, first);
    assert_eq!(runtime.visible_entities().npcs[0].revision, turned.revision);

    chat.converse(second, |engaged| *engaged = Some(npc.actor))
        .expect("session");
    for session in [second, first] {
        chat.face_newest_customer(&mut runtime, session);
        assert_eq!(shown_direction(&runtime, npc.actor), StepDirection::North);
    }

    assert!(chat.end_engagement(second, npc.actor));
    // A diagonal customer is faced north or south.
    for (x, y) in [(1, 0), (0, 1)] {
        let mut positions = runtime.borrow_movement_position();
        let standing = positions.read(first_actor).expect("position");
        let next = MovementLocalPosition {
            x: standing.position().x + x,
            y: standing.position().y + y,
            ..standing.position()
        };
        positions.commit_cardinal(standing, next).expect("step");
    }
    chat.face_newest_customer(&mut runtime, first);
    assert_eq!(shown_direction(&runtime, npc.actor), StepDirection::South);
}
