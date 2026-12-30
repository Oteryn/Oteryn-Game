//! Lane qh: registered authored bindings driven by literal USE on an unmodified native map crop.
//! The quest catalogue is the production embedded one; nothing here supplies a callback.
use super::fixture::{Harness, debug, id};
use super::questpc8_authored_programmes_fixtures::use_target;
use super::{TestResult, quest_world_callbacks_fixtures};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use crate::map::{overlay::TilePos, view::MapFacts};
use oteryn_gameplay_quests::quest::authored_bindings::Bindings;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Offering, Position};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, decode_use_result,
    encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

#[path = "qh_authored_cases_fixtures/small_ruby.rs"]
pub(super) mod small_ruby;

pub(super) const SMALL_SAPPHIRE: &str = "authored-qh-small-sapphire";
const SMALL_SAPPHIRE_CHEST: TilePos = TilePos {
    x: 32962,
    y: 32429,
    floor: -7,
};
pub(super) const TOP_OF_THE_CITY: &str = "authored-qh-top-of-the-city";
pub(super) const AMBUSH: &str = "authored-qh-jimmy-ambush";
const IRIANA: Position = Position {
    x: 32849,
    y: 31300,
    floor: -7,
};
const JIMMY: Position = Position {
    x: 32857,
    y: 31383,
    floor: -6,
};
const CELLAR: Position = Position {
    x: 32808,
    y: 31252,
    floor: -8,
};
pub(super) const TOP_OF_THE_CITY_CRATE: Position = Position {
    x: 32807,
    y: 31252,
    floor: -8,
};

pub(super) const DIG: &str = "authored-qh-top-of-the-city-dig";
pub(super) const BARE: &str = "authored-qh-top-of-the-city-dig-bare";
pub(super) const WRONG_TOOL: &str = "authored-qh-top-of-the-city-dig-wrong-tool";
pub(super) const NO_PICK: &str = "authored-qh-top-of-the-city-dig-no-pick";
pub(super) const DIRT: Position = Position {
    x: 32803,
    y: 31259,
    floor: -8,
};
const BEFORE_DIG: Position = Position {
    x: 32804,
    y: 31258,
    floor: -8,
};
const TUNNEL: Position = Position { floor: -9, ..DIRT };
const DIG_CALLBACK: &str = "oteryn:quest-callback/authored-top-of-the-city-dig";
use oteryn_gameplay_quests::quest::top_of_the_city::{
    ASSASSINS, PURSUIT, PURSUIT_COMPLETE, STAGE as CITY_STAGE,
};
const PICK: &str = "oteryn:item.tibia.i3456";
const OBSIDIAN_KNIFE: &str = "oteryn:item.tibia.i5908";

/// The walkable tile north of Iriana; the pinned map blocks the diagonal tile north-west of her.
pub(super) const fn city_start() -> Position {
    Position {
        x: 32849,
        y: 31299,
        floor: -7,
    }
}

pub(super) fn is_city(name: &str) -> bool {
    matches!(name, TOP_OF_THE_CITY | AMBUSH) || is_dig(name)
}

pub(super) fn is_dig(name: &str) -> bool {
    matches!(name, DIG | BARE | WRONG_TOOL | NO_PICK)
}

pub(super) const fn dig_start() -> Position {
    BEFORE_DIG
}

pub(super) fn is_case(name: &str) -> bool {
    name.starts_with("authored-qh-")
}

/// The registered production binding, parsed from the same committed document the server embeds.
pub(super) fn callback(name: &str) -> TestResult<Callback> {
    let (document, key) = match name {
        small_ruby::NAME => (
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/quests/authored-bindings/small_ruby_quest.json"
            )),
            "oteryn:quest-callback/authored-small-ruby-field",
        ),
        SMALL_SAPPHIRE => (
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/quests/authored-bindings/small_sapphire_quest.json"
            )),
            "oteryn:quest-callback/authored-small-sapphire-chest",
        ),
        TOP_OF_THE_CITY | AMBUSH | DIG | BARE | WRONG_TOOL | NO_PICK => (
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/quests/authored-bindings/top_of_the_city_quest.json"
            )),
            if is_dig(name) {
                DIG_CALLBACK
            } else {
                "oteryn:quest-callback/authored-top-of-the-city-crate"
            },
        ),
        _ => return Err(format!("unknown qh case {name}").into()),
    };
    Bindings::parse(document.as_bytes())?
        .world_callbacks()
        .find(|callback| callback.key == key)
        .cloned()
        .ok_or_else(|| "qh binding has no world callback".into())
}

pub(super) fn world(
    name: &str,
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    if is_dig(name) {
        return super::source_world_crop::compiled_region(
            TilePos {
                x: DIRT.x - 1,
                y: DIRT.y - 1,
                floor: TUNNEL.floor,
            },
            TilePos {
                x: DIRT.x + 1,
                y: DIRT.y + 1,
                floor: DIRT.floor,
            },
            tile(BEFORE_DIG),
            native,
        );
    }
    if matches!(name, AMBUSH | TOP_OF_THE_CITY) {
        // The pinned sectors around these three sites cover the roof route, door and cellar.
        return super::qc_pinned_world::world_near(
            native, &[(IRIANA.x, IRIANA.y), (JIMMY.x, JIMMY.y), (CELLAR.x, CELLAR.y)],
        );
    }
    let (minimum, maximum, start) = match name {
        small_ruby::NAME => {
            return super::source_world_crop::compiled_region(
                TilePos {
                    x: 32435,
                    y: 32173,
                    floor: -15,
                },
                TilePos {
                    x: 32439,
                    y: 32178,
                    floor: -15,
                },
                tile(small_ruby::START),
                native,
            );
        }
        SMALL_SAPPHIRE => (
            TilePos {
                x: 32958,
                y: 32426,
                floor: -7,
            },
            TilePos {
                x: 32966,
                y: 32433,
                floor: -7,
            },
            TilePos {
                x: 32962,
                y: 32430,
                floor: -7,
            },
        ),
        _ => return Err(format!("unknown qh case {name}").into()),
    };
    super::source_world_crop::world(minimum, maximum, start, native)
}

pub(super) async fn exercise(
    name: &str,
    variant: &str,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    match name {
        SMALL_SAPPHIRE => small_sapphire(owner, admitted, h).await,
        AMBUSH => {
            let greeting = match variant {
                "" => None,
                "plain" => Some("hi"),
                "punctuated" => Some("Hi, Jimmy!"),
                _ => return Err(format!("unknown Jimmy greeting variant {variant}").into()),
            };
            ambush_from_completed_pursuit(owner, admitted, h, greeting).await
        }
        // The common scenario uses the base name for native map and callback selection.
        TOP_OF_THE_CITY => match variant {
            "cellar-and-rewards" => city_cellar_and_rewards(owner, admitted, h).await,
            "iriana-start-and-restart" => city_iriana_start_and_restart(owner, admitted, h).await,
            "jimmy-pursuit" => city_jimmy_pursuit(owner, admitted, h).await,
            "journey" => city_journey(owner, admitted, h).await,
            _ => Err(format!("unknown Top of the City variant {variant}").into()),
        },
        DIG | BARE | WRONG_TOOL | NO_PICK => dig(name, owner, admitted, h).await,
        _ => Err(format!("unknown qh case {name}").into()),
    }
}

const fn tile(position: Position) -> TilePos {
    TilePos {
        x: position.x,
        y: position.y,
        floor: position.floor,
    }
}

async fn dig(
    name: &str,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    prepare_city(owner, admitted).await?;
    let npcs = super::classic_quests_fixtures::install(
        owner,
        admitted,
        ["oteryn:npc.iriana", "oteryn:npc.jimmy"],
    )
    .await?;
    let mut sequence = 2000_u64;
    start_city(owner, admitted, h, npcs, &mut sequence).await?;
    dig_cellar(name, owner, admitted, h).await
}

async fn dig_cellar(
    name: &str,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "dig fence")?
        .ok_or("dig fence")?
        .item_fence();
    for (index, item) in [(1, PICK), (2, OBSIDIAN_KNIFE)] {
        if (item == PICK && name != NO_PICK) || (item == OBSIDIAN_KNIFE && name == WRONG_TOOL) {
            quest_world_callbacks_fixtures::input_item(
                owner,
                fence,
                &Offering {
                    position: BEFORE_DIG,
                    item: item.into(),
                    count: 1,
                },
                950 + index,
                true,
            )
            .await?;
        }
    }
    let dirt = target(owner, tile(DIRT))?;
    let map = owner.bundle_map().ok_or("dig map")?;
    assert_eq!(
        super::engitem_seal_paint_fixtures::source_appearances(map, DIRT)?,
        [351, 8504]
    );
    assert_eq!(live(h, 3456).await?, i64::from(name != NO_PICK));

    let command = admitted.continuity.next_command_id;
    let result = if name == BARE {
        use_target(owner, admitted, command, &dirt).await?
    } else {
        let tool = if name == WRONG_TOOL {
            OBSIDIAN_KNIFE
        } else {
            PICK
        };
        let reference = owner
            .active_generation
            .and_then(|g| g.native_gameplay())
            .and_then(|n| n.item_index())
            .and_then(|index| index.definition_ref("Item", tool, "definition-r1"))
            .ok_or("dig tool definition")?;
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::ItemByDefinition(reference),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Object(dirt)),
            use_with_position: None,
        })
        .map_err(debug)?;
        if name == WRONG_TOOL {
            // The ordinary conversion handler requests resync for a non-gathering
            // hotkey (item_craft/conversion.rs). Also check the carried handle below.
            let reply = quest_world_callbacks_fixtures::wire(
                owner, admitted, command, 2, payload.clone(),
            ).await?;
            assert_eq!(decode_use_result(&reply).map_err(debug)?, UseDisposition::StaleState);
            assert_eq!(live(h, 5908).await?, 1);
            owner.clock_origin = owner.clock_origin.checked_sub(std::time::Duration::from_secs(2))
                .ok_or("dig tool clock")?;
            let (next, result, _) = super::item_craft_fixtures::exchange(
                owner, *admitted, admitted.continuity.next_command_id, &payload, Some(reference),
            ).await?;
            *admitted = next;
            assert_eq!(live(h, 5908).await?, 1);
            result
        } else {
            let states = owner.states.clone();
            let runtime = owner.runtime.clone();
            let use_tool = quest_world_callbacks_fixtures::wire(owner, admitted, command, 2, payload);
            let response = if name == DIG {
                let pause = std::sync::Arc::new((tokio::sync::Notify::new(), tokio::sync::Notify::new()));
                *states.quest_callbacks.before_commit.lock().map_err(|_| "commit pause")? = Some(pause.clone());
                quest_world_callbacks_fixtures::use_with_commit_probe(use_tool, &pause, || {
                    assert!(runtime.try_lock().is_ok(), "dig commit holds the channel");
                    assert!(states.spell_states.try_lock().is_ok(), "dig commit holds spell state");
                }).await?
            } else {
                use_tool.await?
            };
            decode_use_result(&response).map_err(debug)?
        }
    };
    let expected = match name {
        DIG => UseDisposition::Committed,
        BARE => UseDisposition::Rejected,
        _ => UseDisposition::NothingToUse,
    };
    assert_eq!(result, expected, "{name} dispatch disposition");
    let position = owner
        .runtime
        .lock()
        .await
        .read_actor_position(admitted.runtime_actor.ok_or("dig actor")?)
        .map_err(debug)?
        .position();
    let expected_position = if name == DIG { TUNNEL } else { BEFORE_DIG };
    assert_eq!(
        position,
        crate::foundation::MovementLocalPosition {
            x: i32::from(expected_position.x),
            y: i32::from(expected_position.y),
            floor: -i16::from(expected_position.floor),
        }
    );
    assert_eq!(track(h, CITY_STAGE).await?, 2);
    let selected_tools: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_quest_world_tool_reads r \
         JOIN game_item_instances i USING(item_instance_id) \
         WHERE r.transition_key=$1 AND i.definition_production_key=$2",
    )
    .bind(DIG_CALLBACK)
    .bind(PICK)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(selected_tools, i64::from(name == DIG), "fenced pick read");
    assert_eq!(live(h, 3456).await?, i64::from(name != NO_PICK));
    Ok(())
}

fn target(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    at: TilePos,
) -> TestResult<WorldObjectTarget> {
    let map = owner.bundle_map().ok_or("map")?;
    let key = crate::map::view::placement_key(at, 1).ok_or("placement key")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    Ok(WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    })
}

async fn live(h: &Harness, item: u16) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT COALESCE(sum(quantity),0)::bigint FROM game_item_instances \
         WHERE definition_production_key=$1 AND lifecycle=1",
    )
    .bind(format!("oteryn:item.tibia.i{item}"))
    .fetch_one(&h.pool)
    .await?)
}

async fn track(h: &Harness, key: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT COALESCE((SELECT value FROM game_character_quest_tracks \
         WHERE character_id=encode($1,'hex')::uuid AND track_key=$2),-1)",
    )
    .bind(id(41).as_slice())
    .bind(key)
    .fetch_one(&h.pool)
    .await?)
}

/// TibiaWiki curid 77574 (Small Sapphire Quest/Spoiler): premium, one chest on Drefia island.
async fn small_sapphire(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    const CHEST: &str = "oteryn:quest-progress/authored/small-sapphire/chest";
    let chest = target(owner, SMALL_SAPPHIRE_CHEST)?;
    let premium = owner.premium_coordinator.take();
    assert_eq!(
        use_target(owner, admitted, 1, &chest).await?,
        UseDisposition::Rejected,
        "free account cannot claim the premium chest"
    );
    assert_eq!(track(h, CHEST).await?, -1);
    assert_eq!(live(h, 3029).await?, 0);
    owner.premium_coordinator = premium;
    owner.admit_premium(id(40), admitted.game_session_id);
    assert_eq!(
        use_target(owner, admitted, 2, &chest).await?,
        UseDisposition::Committed
    );
    assert_eq!(track(h, CHEST).await?, 1);
    for (item, count) in [(2853, 1), (3029, 1), (3031, 50), (2822, 1), (637, 1)] {
        assert_eq!(live(h, item).await?, count, "reward item {item}");
    }
    let nested: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_item_nested_entries e \
         JOIN game_item_instances c ON c.item_instance_id=e.parent_item_instance_id \
         WHERE c.definition_production_key='oteryn:item.tibia.i2853' AND c.lifecycle=1",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(nested, 4, "all four rewards sit inside the one bag");
    let before: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_instances")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(
        use_target(owner, admitted, 2, &chest).await?,
        UseDisposition::Committed,
        "replay of the same command returns the recorded result"
    );
    assert_eq!(
        use_target(owner, admitted, 3, &target(owner, SMALL_SAPPHIRE_CHEST)?).await?,
        UseDisposition::Rejected,
        "the chest is claimed once"
    );
    let after: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_instances")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(after, before, "no second reward is minted");
    Ok(())
}

async fn prepare_city(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    owner.admit_premium(id(40), admitted.game_session_id);
    let mut selected = admitted
        .continuity
        .selected_capabilities
        .as_slice()
        .to_vec();
    selected.extend([3, 4, 6, 7, 11, 15, 18]);
    selected.sort_unstable();
    selected.dedup();
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(&offered, &selected)
            .ok_or("capabilities")?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    Ok(())
}

async fn start_city(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    [iriana, jimmy]: [EntityRef; 2],
    sequence: &mut u64,
) -> TestResult {
    for (npc, word, stage) in [(iriana, "quest", 1), (jimmy, "iriana", 2)] {
        assert_eq!(
            super::questpc7_outfit_items_fixtures::talk(owner, admitted, npc, sequence, word)
                .await?,
            NpcIntentDisposition::Ok,
            "{word}"
        );
        assert_eq!(track(h, CITY_STAGE).await?, stage, "{word}");
        if stage == 1 {
            // These cases qualify the cellar's tool rule. The roof route has its own framed case.
            super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
                h,
                owner,
                admitted,
                &[(PURSUIT.into(), PURSUIT_COMPLETE), (ASSASSINS.into(), 3)],
                120,
            )
            .await?;
            owner
                .refresh_quest_session(admitted.game_session_id, false)
                .await;
        }
    }
    Ok(())
}

// A local Say selects its NPC by proximity.
pub(super) async fn framed_talk(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc_actor: impl Into<Option<EntityRef>>,
    text: &str,
    expected_disposition: NpcIntentDisposition,
    expected_line: Option<&str>,
) -> TestResult {
    let npc_actor = npc_actor.into();
    let greet = npc_actor.is_some()
        && matches!(
            text,
            "quest"
                | "iriana"
                | "lantern"
                | "report"
                | "survey"
                | "quarry survey"
                | "quarry report"
                | "windward survey"
                | "windward report"
        );
    framed_talk_with(
        owner,
        admitted,
        npc_actor,
        greet,
        text,
        expected_disposition,
        expected_line,
    )
    .await
}

/// Words that the player says to an NPC, and what must come back. The words before the last
/// turn may only open the topic of the next one.
pub(super) struct Turn<'a> {
    pub(super) words: &'a str,
    pub(super) disposition: NpcIntentDisposition,
    pub(super) line: Option<&'a str>,
}

/// One connection: the greeting when `greet`, then the words.
pub(super) async fn framed_talk_with(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc_actor: Option<EntityRef>,
    greet: bool,
    text: &str,
    expected_disposition: NpcIntentDisposition,
    expected_line: Option<&str>,
) -> TestResult {
    let turn = Turn {
        words: text,
        disposition: expected_disposition,
        line: expected_line,
    };
    framed_talk_turns(owner, admitted, npc_actor, greet, &[turn]).await
}

/// One connection: the greeting when `greet`, then every turn. A new connection would end the
/// conversation and lose its topic. The server takes four intents in one second.
pub(super) async fn framed_talk_turns(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc_actor: Option<EntityRef>,
    greet: bool,
    turns: &[Turn<'_>],
) -> TestResult {
    use crate::foundation::{MessageType, decode_wire_envelope};
    use crate::gameplay_transport::connection::ConnectionEnd;
    use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
    use oteryn_protocol_oteryn::chat;
    use oteryn_protocol_oteryn::npc_service::{
        COMMAND_TYPE_NPC_TALK_INTENT, NpcTalkIntent, STATE_DOMAIN_NPC_CONVERSATION,
        decode_npc_conversation, decode_npc_intent_result, encode_npc_talk_intent,
    };
    use oteryn_protocol_oteryn::{
        ClientCommandValue, CommandStatus, decode_command_result, decode_state_delta,
        encode_client_command,
    };
    use tokio::io::AsyncWriteExt;

    let spoken = turns
        .iter()
        .map(|turn| (turn.words, turn.line))
        .collect::<Vec<_>>();
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("NPC command window")?;
    let before = *admitted;
    // A fresh join snapshot ends the conversation, so the greeting and the words share one connection.
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let ended =
            super::quest_world_callbacks_fixtures::boxed_quest_connection(&mut server, before, owner)
                .await;
        drop(server);
        ended
    };
    let driving = async {
        while decode_wire_envelope(&read_frame(&mut client).await?)
            .map_err(debug)?
            .message_type()
            != MessageType::SnapshotCommit
        {}
        let first = before.continuity.next_command_id;
        let hello = Turn {
            words: "hi",
            disposition: NpcIntentDisposition::Ok,
            line: None,
        };
        let hello = turns
            .iter()
            .find(|turn| turn.words == hello.words)
            .unwrap_or(&hello);
        let greeting = greet.then_some(hello);
        for (offset, turn) in greeting.into_iter().chain(turns).enumerate() {
            let words = turn.words;
            let command_id = first + u64::try_from(offset)?;
            let (command_type, payload) = if let Some(npc_actor) = npc_actor {
                let payload = encode_npc_talk_intent(&NpcTalkIntent {
                    npc_actor,
                    text: words.into(),
                })
                .map_err(debug)?;
                (COMMAND_TYPE_NPC_TALK_INTENT, payload)
            } else {
                let payload = chat::encode_chat_intent(&chat::ChatIntent::Say {
                    mode: chat::ChatSpeechMode::Say,
                    text: words.into(),
                })
                .map_err(debug)?;
                (chat::COMMAND_TYPE_CHAT_INTENT, payload)
            };
            let frame = encode_client_command(
                before.continuity.connection_generation,
                &ClientCommandValue {
                    command_id,
                    command_type,
                    payload: &payload,
                },
            )
            .map_err(debug)?;
            write_frame(&mut client, &frame).await?;
            let mut acknowledged = false;
            let mut found_line = false;
            let is_subject = turns.iter().any(|own| own.words == words);
            let expected = turn.line;
            let disposition = turn.disposition;
            let status = if disposition == NpcIntentDisposition::Rejected {
                CommandStatus::Rejected
            } else {
                CommandStatus::Accepted
            };
            while !acknowledged || (!is_subject || expected.is_some()) && !found_line {
                let frame = read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() == MessageType::LivenessProbe {
                    super::qengine_rewards_fixtures::acknowledge_probe(
                        &mut client,
                        before.continuity.connection_generation,
                        envelope.payload(),
                    )
                    .await?;
                } else if envelope.message_type() == MessageType::CommandResult {
                    let result = decode_command_result(envelope.payload()).map_err(debug)?;
                    assert_eq!(result.command_id, command_id);
                    assert_eq!(result.status, status, "{words}");
                    if npc_actor.is_some() {
                        assert_eq!(
                            decode_npc_intent_result(result.payload).map_err(debug)?,
                            disposition,
                            "{words}"
                        );
                    } else {
                        let reply = chat::decode_chat_intent_result(result.payload).map_err(debug)?;
                        assert_eq!(reply.disposition, chat::ChatDisposition::Ok);
                    }
                    acknowledged = true;
                } else if envelope.message_type() == MessageType::StateDelta {
                    let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                    if npc_actor.is_none()
                        && delta.domain_id == chat::STATE_DOMAIN_CHAT
                        && delta.delta_type == chat::DELTA_TYPE_CHAT_LINE_V1
                        && let chat::ChatLine::Local { text, speaker_name, .. } =
                            chat::decode_chat_line(delta.payload).map_err(debug)?
                    {
                        found_line |= speaker_name == "Iriana" && Some(text.as_str()) == expected;
                    }
                    if let Some(npc_actor) = npc_actor
                        && delta.domain_id == STATE_DOMAIN_NPC_CONVERSATION
                        && acknowledged
                    {
                        let dialogue = decode_npc_conversation(delta.payload).map_err(debug)?;
                        found_line |= match expected {
                            Some(line) => {
                                let matches = dialogue.lines.iter().any(|actual| actual == line);
                                if disposition == NpcIntentDisposition::Rejected {
                                    assert!(
                                        matches,
                                        "NPC_TALK {words:?} returned {:?}, expected {line:?}",
                                        dialogue.lines
                                    );
                                }
                                matches
                            }
                            None => dialogue.open.is_some_and(|(actor, _)| actor == npc_actor),
                        };
                    }
                }
            }
            if npc_actor.is_none() && found_line {
                assert!(owner.states.npc_conversations.recovered_reply_lines(before.game_session_id)
                    .is_none_or(|(original, _, _)| original != command_id),
                    "local greeting must not replay as NPC dialogue");
            }
        }
        client.shutdown().await?;
        Ok(())
    };
    let (ended, result): (_, TestResult) = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        super::fixture::join_two(serving, driving),
    )
    .await
    .map_err(|_| {
        format!("NPC_TALK {spoken:?} timed out waiting for an acknowledgement or a line")
    })?;
    result?;
    let ConnectionEnd::AdmittedThenDisconnected(current) = ended else {
        return Err(format!("NPC_TALK {spoken:?} did not disconnect normally: {ended:?}").into());
    };
    *admitted = current;
    Ok(())
}

async fn while_spell_state_is_busy<T>(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    work: impl std::future::Future<Output = T>,
) -> TestResult<T> {
    use std::future::poll_fn;
    use std::task::Poll;
    let held = owner.states.spell_states.lock().await;
    let mut work = std::pin::pin!(work);
    poll_fn(|cx| {
        assert!(
            work.as_mut().poll(cx).is_pending(),
            "command waits for spell state"
        );
        assert!(
            owner.runtime.try_lock().is_ok(),
            "unrelated Channel work can still lock Runtime"
        );
        Poll::Ready(())
    })
    .await;
    drop(held);
    Ok(tokio::time::timeout(std::time::Duration::from_secs(5), work).await?)
}

async fn assert_completion_reply_does_not_hold_runtime(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    iriana: EntityRef,
) -> TestResult {
    use crate::gameplay_transport::connection::UseCommand;
    use oteryn_protocol_oteryn::npc_service::NpcTalkIntent;

    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("NPC command window")?;
    let actor = admitted.runtime_actor.ok_or("city actor")?;
    let command = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: admitted.continuity.next_command_id,
        item_fence: None, // The stage-five reply needs no durable mutation.
    };
    let intent = |text: &str| NpcTalkIntent {
        npc_actor: iriana,
        text: text.into(),
    };
    assert_eq!(
        owner
            .npc_talk(actor, command, intent("hi"))
            .await
            .disposition,
        NpcIntentDisposition::Ok
    );
    let reply =
        while_spell_state_is_busy(owner, owner.npc_talk(actor, command, intent("quest"))).await?;
    assert_eq!(reply.disposition, NpcIntentDisposition::Ok);
    assert_eq!(
        reply.conversation.ok_or("Iriana's completion reply")?.lines,
        ["Thank you for getting my chest back."]
    );
    Ok(())
}

async fn relocate_city(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    at: Position,
) -> TestResult {
    super::m01b_explore_fixtures::koshei::relocate(
        owner,
        admitted.runtime_actor.ok_or("city actor")?,
        admitted.game_session_id,
        at,
    )
    .await
}

#[path = "qh_authored_cases_fixtures/city_route.rs"]
mod city_route;

fn city_npc_table() -> TestResult<oteryn_world_bundle::npc::Table> {
    let (bytes, _) = super::qc_pinned_world::artifact()?;
    Ok(oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?.npcs)
}

async fn install_city_npcs(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    table: &oteryn_world_bundle::npc::Table,
) -> TestResult<[EntityRef; 2]> {
    super::classic_quests_fixtures::install_published(
        owner,
        admitted,
        ["oteryn:npc.iriana", "oteryn:npc.jimmy"],
        table,
    )
    .await
}

/// TibiaWiki curid 31073 oldid 1050120 (Top of the City Quest/Spoiler): Iriana sends the player
/// to Jimmy, who wants a food crate from the tavern cellar in exchange for Iriana's Chest.
/// The cellar is tested at its source endpoint. The roof approach is walked between both published NPCs.
async fn city_iriana_start_and_restart(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    prepare_city(owner, admitted).await?;
    let table = city_npc_table()?;
    for (key, expected) in [("oteryn:npc.iriana", IRIANA), ("oteryn:npc.jimmy", JIMMY)] {
        let row = table
            .npcs
            .iter()
            .find(|row| row.key == key)
            .ok_or_else(|| format!("missing published placement for {key}"))?;
        let [placement] = row.placements.as_slice() else {
            return Err(format!("expected one placement for {key}").into());
        };
        assert_eq!(
            (placement.x, placement.y, placement.floor),
            (expected.x, expected.y, expected.floor),
            "{key}"
        );
    }
    let [iriana, jimmy] = install_city_npcs(owner, admitted, &table).await?;

    // Qualify the crate gate before the character starts the quest.
    relocate_city(owner, admitted, CELLAR).await?;
    let crate_target = target(owner, tile(TOP_OF_THE_CITY_CRATE))?;
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        use_target(owner, admitted, command, &crate_target).await?,
        UseDisposition::Rejected,
        "the cellar crate waits for Jimmy's mission"
    );
    assert_eq!(live(h, 8772).await?, 0);
    relocate_city(owner, admitted, city_start()).await?;
    framed_talk(
        owner,
        admitted,
        iriana,
        "quest",
        NpcIntentDisposition::Ok,
        None,
    )
    .await?;
    assert_eq!(track(h, CITY_STAGE).await?, 1);
    city_route::assert_door_watchdog(owner, admitted).await?;
    // Bound the complete pursuit, including paced movement and dialogue.
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(300);
    city_route::lose_trail(owner, admitted, deadline).await?;
    assert_eq!(
        track(h, PURSUIT).await?,
        PURSUIT_COMPLETE + 1,
        "wrong lane persisted as lost"
    );
    assert_eq!(
        city_route::use_jimmy_door(owner, admitted, deadline).await?,
        UseDisposition::Locked,
        "the wrong bridge lane loses the trail",
    );
    relocate_city(owner, admitted, city_route::JIMMY_STOP).await?;
    framed_talk(
        owner,
        admitted,
        jimmy,
        "iriana",
        NpcIntentDisposition::Rejected,
        None,
    )
    .await?;
    assert_eq!(
        track(h, CITY_STAGE).await?,
        1,
        "Jimmy's dialogue also requires the pursuit"
    );

    relocate_city(owner, admitted, city_start()).await?;
    assert_iriana_restart(owner, admitted, h, iriana, "Hi, Iriana!").await?;
    for greeting in ["hi", "Hi, Iriana!"] {
        city_route::lose_trail(owner, admitted, deadline).await?;
        relocate_city(owner, admitted, city_start()).await?;
        assert_iriana_restart(owner, admitted, h, None, greeting).await?;
    }
    Ok(())
}

async fn city_jimmy_pursuit(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    prepare_city(owner, admitted).await?;
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, admitted).await?;
    let [_, jimmy] = install_city_npcs(owner, admitted, &city_npc_table()?).await?;
    // Iriana has started the quest (stage 1) and reset the pursuit to 0.
    seed_city_progress(owner, admitted, h, &[(CITY_STAGE, 1), (PURSUIT, 0)]).await?;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(300);
    city_route::roof_to_door(owner, admitted, deadline).await?;
    assert_eq!(
        track(h, PURSUIT).await?,
        PURSUIT_COMPLETE,
        "correct lanes completed the pursuit"
    );
    assert_eq!(
        city_route::use_jimmy_door(owner, admitted, deadline).await?,
        UseDisposition::Committed,
        "Iriana restarts the pursuit after a wrong lane",
    );
    city_route::assert_door_does_not_hold_runtime(owner, admitted).await?;
    city_route::enter_jimmy(owner, admitted, deadline).await?;
    city_route::assert_guest_blocked(owner, admitted, h, deadline).await?;
    jimmy_ambush(owner, admitted, h, jimmy, Some("hello Jimmy")).await
}

async fn seed_city_progress(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    tracks: &[(&str, i64)],
) -> TestResult {
    let values: Vec<_> = tracks.iter().map(|&(key, value)| (key.into(), value)).collect();
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h, owner, admitted, &values, 120,
    )
    .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    Ok(())
}

async fn city_cellar_and_rewards(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    prepare_city(owner, admitted).await?;
    let [iriana, jimmy] = install_city_npcs(owner, admitted, &city_npc_table()?).await?;
    // Jimmy has assigned the crate (stage 2) after the completed pursuit and three deaths.
    seed_city_progress(
        owner, admitted, h, &[(CITY_STAGE, 2), (PURSUIT, PURSUIT_COMPLETE), (ASSASSINS, 3)],
    ).await?;
    relocate_city(owner, admitted, CELLAR).await?;
    finish_city(owner, admitted, h, [iriana, jimmy]).await
}

async fn city_journey(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    prepare_city(owner, admitted).await?;
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, admitted).await?;
    let [iriana, jimmy] = install_city_npcs(owner, admitted, &city_npc_table()?).await?;
    assert_eq!(completion_receipts(h).await?, 0);
    assert_eq!(track(h, CITY_STAGE).await?, -1);
    framed_talk(owner, admitted, iriana, "hi", NpcIntentDisposition::Ok, Some("Are you here to help me? That masked guy has stolen my complete daily earnings! Ask me for a quest if you are willing to help me.")).await?;
    framed_talk(
        owner,
        admitted,
        iriana,
        "quest",
        NpcIntentDisposition::Ok,
        None,
    )
    .await?;
    assert_eq!(track(h, CITY_STAGE).await?, 1);

    framed_talk(owner, admitted, iriana, "quest", NpcIntentDisposition::Ok, Some("I've seen you writing down what needs to be done. Take a look at your notes instead of bothering me.")).await?;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(300);
    city_route::roof_to_door(owner, admitted, deadline).await?;
    assert_eq!(track(h, PURSUIT).await?, PURSUIT_COMPLETE);
    assert_eq!(
        city_route::use_jimmy_door(owner, admitted, deadline).await?,
        UseDisposition::Committed
    );
    city_route::enter_jimmy(owner, admitted, deadline).await?;
    jimmy_ambush(owner, admitted, h, jimmy, Some("hello Jimmy")).await?;

    relocate_city(owner, admitted, BEFORE_DIG).await?;
    dig_cellar(DIG, owner, admitted, h).await?;
    city_route::rope_out_of_tunnel(owner, admitted, deadline).await?;
    finish_city(owner, admitted, h, [iriana, jimmy]).await
}

async fn finish_city(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    [iriana, jimmy]: [EntityRef; 2],
) -> TestResult {
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        use_target(
            owner,
            admitted,
            command,
            &target(owner, tile(TOP_OF_THE_CITY_CRATE))?
        )
        .await?,
        UseDisposition::Committed
    );
    assert_eq!(track(h, CITY_STAGE).await?, 3);
    assert_eq!(live(h, 8772).await?, 1, "one food crate");
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        use_target(
            owner,
            admitted,
            command,
            &target(owner, tile(TOP_OF_THE_CITY_CRATE))?
        )
        .await?,
        UseDisposition::Rejected,
        "the crate is taken once"
    );
    assert_eq!(live(h, 8772).await?, 1);
    relocate_city(owner, admitted, city_route::JIMMY_STOP).await?;
    framed_talk(
        owner,
        admitted,
        jimmy,
        "hi",
        NpcIntentDisposition::Ok,
        Some("Hello my friend. What's up?"),
    )
    .await?;
    framed_talk(
        owner,
        admitted,
        jimmy,
        "quest",
        NpcIntentDisposition::Ok,
        None,
    )
    .await?;
    assert_eq!(track(h, CITY_STAGE).await?, 4);
    assert_eq!((live(h, 8772).await?, live(h, 8773).await?), (0, 1));
    relocate_city(owner, admitted, city_start()).await?;
    framed_talk(
        owner,
        admitted,
        iriana,
        "hi",
        NpcIntentDisposition::Ok,
        Some("Hello there. Wanna buy some fishing equipment? Just ask me for a trade."),
    )
    .await?;
    framed_talk(
        owner,
        admitted,
        iriana,
        "quest",
        NpcIntentDisposition::Ok,
        None,
    )
    .await?;
    assert_eq!(track(h, CITY_STAGE).await?, 5);
    assert_eq!((live(h, 8773).await?, live(h, 5921).await?), (0, 10));
    let completed = completion_receipts(h).await?;
    assert_eq!(completed, 1, "the quest completes once");
    assert_completion_reply_does_not_hold_runtime(owner, admitted, iriana).await?;
    framed_talk(
        owner,
        admitted,
        iriana,
        "quest",
        NpcIntentDisposition::Ok,
        Some("Thank you for getting my chest back."),
    )
    .await?;
    assert_eq!(
        completion_receipts(h).await?,
        completed,
        "no second completion receipt"
    );
    assert_eq!(live(h, 5921).await?, 10, "no second reward");
    Ok(())
}

async fn completion_receipts(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$1 AND completes",
    )
    .bind("oteryn:quest.authored.top_of_the_city_quest")
    .fetch_one(&h.pool)
    .await?)
}


async fn assert_iriana_restart(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    iriana: impl Into<Option<EntityRef>>,
    greeting: &str,
) -> TestResult {
    assert_eq!(track(h, PURSUIT).await?, PURSUIT_COMPLETE + 1);
    framed_talk(
        owner,
        admitted,
        iriana,
        greeting,
        NpcIntentDisposition::Ok,
        Some("What happened?! Did you lose track of him? I'm sure he'll come back, he always does. Try to track him down from here once more."),
    )
    .await?;
    assert_eq!(track(h, PURSUIT).await?, 0);
    Ok(())
}

async fn ambush_from_completed_pursuit(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    greeting: Option<&str>,
) -> TestResult {
    prepare_city(owner, admitted).await?;
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, admitted).await?;
    let [iriana, jimmy] = super::classic_quests_fixtures::install_positions(
        owner, admitted, ["oteryn:npc.iriana", "oteryn:npc.jimmy"], [IRIANA, JIMMY],
    ).await?;
    framed_talk(owner, admitted, iriana, "quest", NpcIntentDisposition::Ok, None).await?;
    assert_eq!(track(h, CITY_STAGE).await?, 1);
    if greeting.is_none() {
        super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
            h, owner, admitted, &[(PURSUIT.into(), PURSUIT_COMPLETE + 1)], 119,
        ).await?;
        owner.refresh_quest_session(admitted.game_session_id, false).await;
        assert_iriana_restart(owner, admitted, h, iriana, "hi").await?;
    }
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h, owner, admitted, &[(PURSUIT.into(), PURSUIT_COMPLETE)], 120,
    ).await?;
    owner.refresh_quest_session(admitted.game_session_id, false).await;
    relocate_city(owner, admitted, city_route::JIMMY_STOP).await?;
    jimmy_ambush(owner, admitted, h, jimmy, greeting).await
}

async fn jimmy_ambush(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    jimmy: EntityRef,
    first_addressed: Option<&str>,
) -> TestResult {
    use oteryn_protocol_oteryn::chat::{ChatDisposition, ChatIntent, ChatLine, ChatSpeechMode};
    assert!(owner.states.npc_conversations.jimmy_roster_for_fixture()?.is_empty());
    if let Some(greeting) = first_addressed {
        framed_talk(
            owner,
            admitted,
            jimmy,
            greeting,
            NpcIntentDisposition::Ok,
            Some("Get him!!"),
        )
        .await?;
    } else {
        let session = admitted.game_session_id;
        owner.open_npc_session(session).await;
        let say = ChatIntent::Say { mode: ChatSpeechMode::Say, text: "hi".into() };
        let result = owner.chat_speak(admitted.runtime_actor.ok_or("player")?, session,
            admitted.continuity.next_command_id, &say).await;
        assert_eq!(result.disposition, ChatDisposition::Ok);
        assert!(owner.states.chat.drain(session).iter().any(|line|
            matches!(line, ChatLine::Local { text, .. } if text == "Get him!!")));
    }
    let wave = owner.states.npc_conversations.jimmy_roster_for_fixture()?;
    assert_eq!(wave.len(), 3);
    framed_talk(
        owner,
        admitted,
        jimmy,
        "hello Jimmy",
        NpcIntentDisposition::Ok,
        Some("Get him!!"),
    )
    .await?;
    let assassins = owner.states.npc_conversations.jimmy_roster_for_fixture()?;
    assert_eq!(assassins.len(), 3);
    assert_eq!(assassins, wave);
    framed_talk(
        owner,
        admitted,
        jimmy,
        "hi",
        NpcIntentDisposition::Ok,
        Some("Get him!!"),
    )
    .await?;
    assert_eq!(
        owner.states.npc_conversations.jimmy_roster_for_fixture()?,
        assassins
    );
    framed_talk(
        owner,
        admitted,
        jimmy,
        "iriana",
        NpcIntentDisposition::Rejected,
        None,
    )
    .await?;
    for (i, assassin) in assassins.into_iter().enumerate() {
        super::engworldchg_journals_fixtures::kill_actor(
            owner,
            admitted,
            assassin,
            8000 + u64::try_from(i)?,
        )
        .await?;
        assert_eq!(
            track(h, ASSASSINS).await?,
            i64::try_from(i + 1)?
        );
    }
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    framed_talk(
        owner,
        admitted,
        jimmy,
        "hi",
        NpcIntentDisposition::Ok,
        Some("Not bad, not bad....why did you follow me?"),
    )
    .await?;
    framed_talk(
        owner,
        admitted,
        jimmy,
        "iriana",
        NpcIntentDisposition::Ok,
        None,
    )
    .await?;
    assert_eq!(track(h, CITY_STAGE).await?, 2);
    Ok(())
}
