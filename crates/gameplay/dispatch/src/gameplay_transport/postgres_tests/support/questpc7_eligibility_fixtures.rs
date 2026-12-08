use super::fixture::{Harness, debug, id};

use super::{AdmittedSession, ComposedFreshAdmission, TestResult};

use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;

use oteryn_gameplay_quests::quest::world_callbacks::Position;

pub(super) const MAKE_BELIEVE_CASE: &str = "questpc7-eligibility-make-believe-high";
pub(super) const OUTFIT_JOURNAL_CASE: &str = "questpc7-eligibility-journal-high";
pub(super) const STOREHOUSE: Position = Position {
    x: 32949,
    y: 32103,
    floor: -7,
};
const CARGO_CRATE: Position = Position { y: 32102, ..STOREHOUSE };
const BOARDING_APPROACH: Position = Position { x: 32955, ..STOREHOUSE };
const SHIP_HOLD: Position = Position { x: 34011, y: 32475, floor: -6 };
const SALGADORA_DOCK: Position = Position { x: 34010, y: 32476, floor: -6 };
const SALGADORA_PLANK: Position = Position { x: 34009, ..SALGADORA_DOCK };
pub(super) const WAYLAND: Position = Position { x: 32960, y: 32075, floor: -6 };
// Centre the existing Thalassara map crop between the dock and Pocaro.
pub(super) const POCARO: Position = Position {
    x: 34042,
    y: 32504,
    floor: -6,
};
const MAYOR_POCARO: Position = Position {
    x: 34073,
    y: 32504,
    floor: -6,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PassageCase {
    Opens,
    CrateDisguise,
    WarehouseHazards,
    Refuses,
    StagingAccepted,
    StagingConfirmed,
}

std::thread_local! {
    // The scenario runs its async body on the same dedicated test thread.
    static PASSAGE_CASE: std::cell::Cell<Option<PassageCase>> = const { std::cell::Cell::new(None) };
}

pub(super) fn passage_scenario(case: PassageCase) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        MAKE_BELIEVE_CASE,
        256 << 20,
        move || {
            PASSAGE_CASE.set(Some(case));
            super::quest_world_callbacks_fixtures::scenario(MAKE_BELIEVE_CASE, WAYLAND, false)
        },
    )
}

pub(super) async fn complete_parent_key(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    parent: &str,
) -> TestResult {
    use crate::durability::quest_state::{
        QuestCause, QuestTransitionOutcome, QuestTransitionRequest,
    };
    use crate::foundation::{CommandId, CommandRef};
    use oteryn_gameplay_quests::quest::{
        QuestComparison, QuestEffect, QuestEffectKind, QuestStateCatalogue, QuestTrack,
        QuestTransition,
    };
    let slug = parent.rsplit('.').next().ok_or("parent key")?;
    let track_value = format!("oteryn:quest-progress/fixture/prior-{slug}");
    let key_value = format!("oteryn:quest-transition/fixture/prior-{slug}-completed");
    let track = track_value.as_str();
    let key = key_value.as_str();
    let catalogue = std::sync::Arc::new(
        QuestStateCatalogue::new(
            "content-1",
            vec![QuestTrack {
                key: track.into(),
                quest: parent.into(),
                initial: 0,
                min: 0,
                max: 1,
            }],
            vec![QuestTransition {
                key: key.into(),
                quest: parent.into(),
                effects: vec![QuestEffect {
                    track: track.into(),
                    from: QuestComparison::Eq(0),
                    effect: QuestEffectKind::Set(1),
                }],
                completes: true,
                experience: None,
                world_change: None,
            }],
        )
        .map_err(debug)?,
    );
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
    let result = slot
        .commit_quest_transition(
            owner.root,
            owner.character,
            owner.holder,
            fence,
            QuestTransitionRequest {
                transition_key: key.into(),
                cause: QuestCause::Command(CommandRef::new(
                    admitted.game_session_id,
                    CommandId::new(1390).map_err(debug)?,
                )),
            },
            catalogue,
        )
        .await
        .map_err(debug)?;
    assert!(matches!(result, QuestTransitionOutcome::Committed(_)));
    drop(slot);
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    Ok(())
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    name: &str,
) -> TestResult {
    let version: String = sqlx::query_scalar("SHOW server_version")
        .fetch_one(&h.pool)
        .await?;
    eprintln!("QUESTPC7_ELIGIBILITY POSTGRES_STARTED version={version}");
    if name == MAKE_BELIEVE_CASE {
        return match PASSAGE_CASE.get() {
            Some(case) => {
                super::quest_world_callbacks_fixtures::pin_scenario_future(|| {
                    exercise_passage(owner, admitted, h, case)
                })
                .await
            }
            None => make_believe_contacts(owner, admitted, h).await,
        };
    }
    let [elane, wayland] = super::classic_quests_fixtures::install(
        owner,
        admitted,
        ["oteryn:npc.elane", "oteryn:npc.wayland_smythers"],
    )
    .await?;
    super::classic_quests_fixtures::talk(owner, admitted, elane, 1300, "hi").await?;
    let before:i64=sqlx::query_scalar("SELECT count(*) FROM game_character_quest_receipts WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).fetch_one(&h.pool).await?;
    let result =
        super::qengine_rewards_fixtures::talk(owner, admitted, elane, 1301, "hunter commission")
            .await?;
    if name.ends_with("no-premium") {
        assert_eq!(
            result,
            NpcIntentDisposition::Rejected,
            "a premium-required quest cannot start with no native premium authority"
        );
    } else {
        assert_eq!(
            result,
            NpcIntentDisposition::Ok,
            "Current native premium authorizes the Hunter start"
        );
        let level:i64=sqlx::query_scalar("SELECT level FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).fetch_one(&h.pool).await?;
        if name.ends_with("high") {
            assert_eq!(level, 1000);
        } else {
            assert!(level < 1000);
        }
        super::classic_quests_fixtures::talk(owner, admitted, wayland, 1310, "hi").await?;
        if name == "questpc7-eligibility-outfit-high" {
            let parent_exists: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM game_character_quest_states
                 WHERE character_id=encode($1,'hex')::uuid
                 AND quest_key='oteryn:quest.authored.make_believe_quest')",
            )
            .bind(id(41).as_slice())
            .fetch_one(&h.pool)
            .await?;
            assert!(!parent_exists, "fresh character has no Make Believe state");
            for command in [1311, 1312] {
                let menu = super::classic_quests_fixtures::talk(
                    owner, admitted, wayland, command, "outfit",
                )
                .await?
                .join(" ")
                .to_ascii_lowercase();
                for option in ["basic", "insignia", "halo"] {
                    assert!(
                        menu.contains(option),
                        "outfit request {command} missing {option}: {menu}"
                    );
                }
            }
            let receipts: Vec<String> = sqlx::query_scalar(
                "SELECT transition_key FROM game_character_quest_receipts
                 WHERE character_id=encode($1,'hex')::uuid
                 AND quest_key='oteryn:quest.authored.illuminated_warrior_outfits_quest'",
            )
            .bind(id(41).as_slice())
            .fetch_all(&h.pool)
            .await?;
            assert_eq!(
                receipts,
                ["oteryn:quest-reward/questpc7-illuminated-intro"],
                "the second outfit request is read-only"
            );
            return Ok(());
        }
        let intro =
            super::qengine_rewards_fixtures::talk(owner, admitted, wayland, 1311, "outfit").await?;
        if name.ends_with("high") {
            assert_eq!(
                intro,
                NpcIntentDisposition::Ok,
                "Wayland starts without Make Believe"
            );
            // Supply the full commission's payment separately from the boss loot tests.
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role = replica")
                .execute(&mut *tx)
                .await?;
            sqlx::query(
                "WITH backpack AS (
                    SELECT * FROM game_item_container_slots
                    WHERE character_id=encode($1,'hex')::uuid
                 ), bags AS (
                    INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,
                        definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
                    SELECT uuidv7(),world_id,'Item','oteryn:item.tibia.i2854','definition-r1',1,1,uuidv7()
                    FROM backpack CROSS JOIN generate_series(1,3)
                    RETURNING item_instance_id,world_id
                 ), placed AS (
                    INSERT INTO game_item_container_entries(character_id,world_id,parent_item_instance_id,
                        item_instance_id,placement_ordinal,placed_transaction_id)
                    SELECT b.character_id,b.world_id,b.item_instance_id,g.item_instance_id,
                        (SELECT COALESCE(max(e.placement_ordinal),0) FROM game_item_container_entries e
                         WHERE e.parent_item_instance_id=b.item_instance_id) + row_number() OVER (),uuidv7()
                    FROM bags g CROSS JOIN backpack b RETURNING item_instance_id
                 ), inputs AS MATERIALIZED (
                    SELECT p.item_instance_id AS bag, b.world_id, b.character_id,
                           uuidv7() AS item, n
                    FROM (SELECT item_instance_id, row_number() OVER (ORDER BY item_instance_id) AS index FROM placed) p
                    CROSS JOIN backpack b CROSS JOIN LATERAL generate_series(1, 16 + (p.index < 3)::integer) n
                 ), minted AS (
                    INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,
                        definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
                    SELECT item,world_id,'Item','oteryn:item.tibia.i54640','definition-r1',100,1,uuidv7()
                    FROM inputs RETURNING item_instance_id
                 )
                 INSERT INTO game_item_container_entries(character_id,world_id,parent_item_instance_id,
                    item_instance_id,placement_ordinal,placed_transaction_id)
                 SELECT character_id,world_id,bag,item,n,uuidv7() FROM inputs
                 JOIN minted ON minted.item_instance_id=inputs.item",
            ).bind(id(41).as_slice()).execute(&mut *tx).await?;
            tx.commit().await?;
            for (command, stage, addon, remaining) in [
                (1312, "basic", 0, 2500),
                (1314, "insignia", 1, 1250),
                (1316, "halo", 2, 0),
            ] {
                for (id, words) in [(command, stage), (command + 1, "yes")] {
                    let result =
                        super::qengine_rewards_fixtures::talk(owner, admitted, wayland, id, words)
                            .await?;
                    assert_eq!(result, NpcIntentDisposition::Ok, "Wayland {stage}: {words}");
                }
                let scraps: i64 = sqlx::query_scalar(
                    "SELECT COALESCE(sum(quantity),0)::bigint FROM game_item_instances
                     WHERE definition_production_key='oteryn:item.tibia.i54640' AND lifecycle=1",
                )
                .fetch_one(&h.pool)
                .await?;
                assert_eq!(
                    scraps, remaining,
                    "Wayland {stage} charges its exact scrap price"
                );
                let granted: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM game_account_appearance_unlocks
                     WHERE unlock_key=$1)",
                )
                .bind(format!(
                    "oteryn:outfit.illuminated_warrior/quest-grant/{addon}"
                ))
                .fetch_one(&h.pool)
                .await?;
                assert!(
                    granted,
                    "Wayland {stage} grants the corresponding appearance"
                );
            }
            let completed: bool = sqlx::query_scalar(
                "SELECT completed_character_revision IS NOT NULL
                 FROM game_character_quest_states WHERE character_id=encode($1,'hex')::uuid
                 AND quest_key='oteryn:quest.authored.illuminated_warrior_outfits_quest'",
            )
            .bind(id(41).as_slice())
            .fetch_one(&h.pool)
            .await?;
            assert!(completed, "Wayland completes the commission after halo");
            let parent_exists: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM game_character_quest_states
                 WHERE character_id=encode($1,'hex')::uuid
                 AND quest_key='oteryn:quest.authored.make_believe_quest')",
            )
            .bind(id(41).as_slice())
            .fetch_one(&h.pool)
            .await?;
            assert!(!parent_exists, "Wayland leaves Make Believe untouched");
            if name == OUTFIT_JOURNAL_CASE {
                assert_completed_commission_journal(owner, admitted).await?;
            }
        } else {
            assert_eq!(
                intro,
                NpcIntentDisposition::Rejected,
                "Wayland retains the level gate"
            );
        }
    }
    let after:i64=sqlx::query_scalar("SELECT count(*) FROM game_character_quest_receipts WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).fetch_one(&h.pool).await?;
    if name.ends_with("no-premium") {
        assert_eq!(
            after, before,
            "denied eligibility creates no quest receipt or progress"
        );
    }
    Ok(())
}

async fn assert_completed_commission_journal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    use crate::gameplay_transport::capabilities::SelectedCapabilities;
    use crate::gameplay_transport::connection::FreshAdmissionAuthority;
    use oteryn_protocol_oteryn::quest_log::CAPABILITY_QUEST_LOG_V1;

    let mut capabilities = admitted.continuity.selected_capabilities.as_slice().to_vec();
    capabilities.push(CAPABILITY_QUEST_LOG_V1);
    capabilities.sort_unstable();
    capabilities.dedup();
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &capabilities)
            .ok_or("Wayland journal capability")?;
    let journal = super::quest_world_callbacks_fixtures::native_journal_description(
        owner, *admitted, "Illuminated Warrior Outfits Quest", "Wayland’s commission", true,
    ).await?;
    assert!(journal.contains("completed the commission") && journal.contains("halo"), "{journal}");
    Ok(())
}

async fn make_believe_contacts(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    use crate::gameplay_transport::capabilities::{
        BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
    };
    use crate::gameplay_transport::quest_log::QuestLogObservation;
    use oteryn_gameplay_npc::npc_command::RATE_WINDOW_MICROS;
    use oteryn_protocol_oteryn::npc_service::{
        CAPABILITY_NPC_SERVICE_V1, COMMAND_TYPE_NPC_TALK_INTENT, MAX_TALK_INTENTS_PER_SECOND,
        NpcTalkIntent, decode_npc_intent_result, encode_npc_talk_intent,
    };

    const QUEST: &str = "oteryn:quest.authored.make_believe_quest";
    const START: &str = "oteryn:quest-reward/make-believe/accept";
    const READY: &str = "oteryn:quest-reward/make-believe/storehouse-ready";
    const DEFENCE: &str = "oteryn:quest-reward/make-believe/salgadara-defence";
    let [wayland, pocaro] = super::classic_quests_fixtures::install_positions(
        owner,
        admitted,
        ["oteryn:npc.wayland_smythers", "oteryn:npc.mayor_pocaro"],
        [WAYLAND, MAYOR_POCARO],
    )
    .await?;
    let mut supported = admitted.continuity.selected_capabilities.as_slice().to_vec();
    supported.push(CAPABILITY_NPC_SERVICE_V1);
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &supported)
            .ok_or("NPC capability selection")?;
    let actor = admitted.runtime_actor.ok_or("Make Believe player")?;
    let session = admitted.game_session_id;
    let entry = owner.runtime.lock().await.read_actor_position(actor).map_err(debug)?.position();
    assert_eq!((entry.x, entry.y, entry.floor), (i32::from(WAYLAND.x) - 1, i32::from(WAYLAND.y), -i16::from(WAYLAND.floor)));
    let words = [
        (wayland, "hi", 0, None),
        (wayland, "further", 0, Some(110)),
        (wayland, "no", 0, Some(0)),
        (wayland, "further", 0, Some(110)),
        (wayland, "yes", 1, Some(0)),
        (wayland, "infiltration", 1, Some(111)),
        (wayland, "no", 1, Some(0)),
        (wayland, "infiltration", 1, Some(111)),
        (wayland, "yes", 2, Some(0)),
        (wayland, "infiltration", 2, Some(111)),
        (wayland, "yes", 2, Some(0)),
        (wayland, "bye", 2, None),
        (pocaro, "hi", 2, None),
        (pocaro, "help", 2, None),
    ];
    let commands = words
        .into_iter()
        .zip(admitted.continuity.next_command_id..)
        .map(|((npc_actor, text, _, _), id)| {
            let payload = encode_npc_talk_intent(&NpcTalkIntent {
                npc_actor,
                text: text.into(),
            })
            .map_err(debug)?;
            Ok((id, COMMAND_TYPE_NPC_TALK_INTENT, payload))
        })
        .collect::<TestResult<_>>()?;
    let entry_session = *admitted;
    let mut recovery_cell = None;
    let replies = super::questl2_fixture::wire_sequence_observed(
        owner,
        admitted,
        commands,
        async |index, reply| {
            assert_eq!(
                decode_npc_intent_result(reply).map_err(debug)?,
                NpcIntentDisposition::Ok,
                "Make Believe NPC command {index}",
            );
            let receipts = sqlx::query_scalar::<_, String>(
                "SELECT transition_key FROM game_character_quest_receipts
                 WHERE quest_key=$1 AND transition_key IN ($2, $3, $4)
                 ORDER BY committed_character_revision LIMIT 4",
            )
            .bind(QUEST)
            .bind(START)
            .bind(READY)
            .bind(DEFENCE)
            .fetch_all(&h.pool)
            .await?;
            let (_, word, stage, topic) = words[index];
            if let Some(topic) = topic {
                assert_eq!(
                    owner
                        .states
                        .npc_conversations
                        .fixture_quest_topic(session)?,
                    topic,
                    "Wayland topic after {word} at command {index}",
                );
            }
            let expected = &[START, READY][..stage];
            assert_eq!(receipts, expected, "progress after NPC command {index}");
            let QuestLogObservation::Changed(journal) =
                owner.quest_log_observation(actor, session, None).await
            else {
                return Err("Make Believe journal unavailable".into());
            };
            assert_eq!(
                journal.titles().iter().any(|(_, name)| name == "Make Believe"),
                !expected.is_empty(),
                "journal visibility follows mission acceptance",
            );
            assert!(journal.copy.quest_state(QUEST).is_none_or(|state| !state.completed));
            assert_eq!(
                journal.copy.track_value("oteryn:quest-progress/make-believe/story").unwrap_or(0),
                i64::try_from(expected.len())?,
                "the live track stops at the confirmed briefing",
            );
            assert_eq!(
                owner.runtime.lock().await.read_actor_position(actor).map_err(debug)?.position(),
                recovery_cell.unwrap_or(entry),
                "the NPC commands do not relocate the player",
            );
            if word == "bye" {
                // Also prove Pocaro refuses progression for a character already
                // near him with a saved briefing, independent of the held passage.
                for (x, y) in [
                    (MAYOR_POCARO.x - 1, MAYOR_POCARO.y), (MAYOR_POCARO.x + 1, MAYOR_POCARO.y),
                    (MAYOR_POCARO.x, MAYOR_POCARO.y - 1), (MAYOR_POCARO.x, MAYOR_POCARO.y + 1),
                ] {
                    if super::classic_quests_fixtures::travel(
                        owner, &entry_session, Position { x, y, floor: MAYOR_POCARO.floor },
                    ).await.is_ok() {
                        recovery_cell = Some(owner.runtime.lock().await
                            .read_actor_position(actor).map_err(debug)?.position());
                        break;
                    }
                }
                assert!(recovery_cell.is_some(), "Pocaro needs a published approach cell");
            }
            if (index + 1).is_multiple_of(MAX_TALK_INTENTS_PER_SECOND as usize) {
                // Wait for the production admission window to expire.
                tokio::time::sleep(std::time::Duration::from_micros(RATE_WINDOW_MICROS)).await;
            }
            Ok(())
        },
    )
    .await?;
    assert_eq!(replies.len(), words.len());
    Ok(())
}

async fn exercise_passage(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    case: PassageCase,
) -> TestResult {
    use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
    use oteryn_protocol_oteryn::npc_service::NpcTalkIntent;
    use oteryn_protocol_oteryn::world_spatial::StepDirection;

    const QUEST: &str = "oteryn:quest.authored.make_believe_quest";
    const STAGING_HASH: &str =
        "2499cbae32c26b754dc40eaec5ba104f016ee2a51288bd47bf04b1fa91d9de1c";

    const ACKNOWLEDGEMENT: &str =
        "You have access to the storehouse where the supply ships for Thalassara are loaded.";
    super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    let [wayland, unrelated, _] = super::classic_quests_fixtures::install_positions(
        owner,
        admitted,
        [
            "oteryn:npc.wayland_smythers",
            "oteryn:npc.elane",
            "oteryn:npc.captain_corsarah",
        ],
        [
            WAYLAND,
            Position {
                x: WAYLAND.x - 2,
                ..WAYLAND
            },
            Position {
                y: SALGADORA_DOCK.y - 1,
                ..SALGADORA_DOCK
            },
        ],
    )
    .await?;
    let blocker = if case == PassageCase::Refuses {
        let mut runtime = owner.runtime.lock().await;
        let other = crate::foundation::GameSessionId::decode(&id(211)).map_err(debug)?;
        let reservation = runtime.reserve_fresh_session(other).map_err(debug)?;
        let other = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(
                other,
                super::quest_world_callbacks_fixtures::local(STOREHOUSE),
            )
            .map_err(debug)?;
        Some(other)
    } else {
        None
    };
    let actor = admitted.runtime_actor.ok_or("Make Believe player")?;
    let session = admitted.game_session_id;
    let position = async || -> TestResult<_> {
        Ok(owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position())
    };
    let confirmed = async || {
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM game_character_quest_receipts
             WHERE transition_key='oteryn:quest-reward/make-believe/storehouse-ready'",
        )
        .fetch_one(&h.pool)
        .await
    };
    // Keep direct NPC authority receipts distinct from later connection commands.
    let mut command_id = 3400_u64;
    let mut talk = async |npc_actor, text: &str| -> TestResult<_> {
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(|()| "quest fence")?
            .ok_or("quest fence missing")?;
        command_id += 1;
        let outcome = owner
            .npc_talk(
                actor,
                UseCommand {
                    game_session_id: session,
                    command_id,
                    item_fence: Some(fence.item_fence()),
                },
                NpcTalkIntent {
                    npc_actor,
                    text: text.into(),
                },
            )
            .await;
        assert!(!outcome.unknown, "{text}");
        // Let consecutive NPC commands use separate admission windows.
        if command_id.is_multiple_of(u64::from(
            oteryn_protocol_oteryn::npc_service::MAX_TALK_INTENTS_PER_SECOND,
        )) {
            tokio::time::sleep(std::time::Duration::from_micros(
                oteryn_gameplay_npc::npc_command::RATE_WINDOW_MICROS,
            ))
            .await;
        }
        Ok(outcome
            .conversation
            .map_or_else(Vec::new, |reply| reply.lines))
    };
    let entry = position().await?;
    talk(wayland, "hi").await?;
    if case == PassageCase::Refuses {
        talk(wayland, "infiltration").await?;
        assert!(
            !talk(wayland, "yes")
                .await?
                .iter()
                .any(|line| line == ACKNOWLEDGEMENT)
        );
        assert_eq!(confirmed().await?, 0, "the mission was never accepted");
    }
    talk(wayland, "further").await?;
    talk(wayland, "yes").await?;
    if case == PassageCase::StagingAccepted {
        restore_staging_pin(h, QUEST, STAGING_HASH).await?;
        owner.reload_quest_copy(session).await;
    }
    talk(wayland, "infiltration").await?;
    if case == PassageCase::Refuses {
        assert!(
            !talk(unrelated, "yes")
                .await?
                .iter()
                .any(|line| line == ACKNOWLEDGEMENT)
        );
        assert_eq!(
            confirmed().await?,
            0,
            "another NPC cannot confirm Wayland's topic"
        );
        talk(wayland, "bye").await?;
        talk(wayland, "hi").await?;
        assert!(
            !talk(wayland, "yes")
                .await?
                .iter()
                .any(|line| line == ACKNOWLEDGEMENT)
        );
        assert_eq!(
            confirmed().await?,
            0,
            "a new conversation has no pending briefing"
        );
        talk(wayland, "infiltration").await?;
        assert!(
            !talk(wayland, "yes")
                .await?
                .iter()
                .any(|line| line == ACKNOWLEDGEMENT)
        );
        assert_eq!(
            confirmed().await?,
            0,
            "an occupied landing must refuse the confirmation"
        );
    } else {
        let lines = talk(wayland, "yes").await?;
        assert!(
            lines.iter().any(|line| line == ACKNOWLEDGEMENT),
            "{lines:?}"
        );
        assert_eq!(confirmed().await?, 1);
        talk(wayland, "yes").await?;
        assert_eq!(
            confirmed().await?,
            1,
            "replayed confirmation has one receipt"
        );
    }
    assert_eq!(
        position().await?,
        entry,
        "the briefing does not relocate the player"
    );
    if let Some(blocker) = blocker {
        owner
            .runtime
            .lock()
            .await
            .remove_test_actor(blocker)
            .map_err(debug)?;
    }
    if case == PassageCase::StagingConfirmed {
        restore_staging_pin(h, QUEST, STAGING_HASH).await?;
        owner.reload_quest_copy(session).await;
    }
    owner.paced_step(actor, session, StepDirection::North).await;
    let expected = if case != PassageCase::Refuses {
        super::quest_world_callbacks_fixtures::local(STOREHOUSE)
    } else {
        entry
    };
    assert_eq!(position().await?, expected, "live storehouse step");
    match case {
        PassageCase::CrateDisguise => verify_crate_disguise(owner, admitted, actor).await?,
        PassageCase::WarehouseHazards => verify_warehouse_hazards(owner, admitted, h, wayland).await?,
        _ => {}
    }
    Ok(())
}

fn warehouse_capabilities(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    use crate::gameplay_transport::capabilities::SelectedCapabilities;
    use crate::gameplay_transport::connection::FreshAdmissionAuthority;

    let mut capabilities = admitted
        .continuity
        .selected_capabilities
        .as_slice()
        .to_vec();
    capabilities.extend([
        oteryn_protocol_oteryn::quest_log::CAPABILITY_QUEST_LOG_V1,
        oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
        oteryn_protocol_oteryn::world_object::CAPABILITY_ITEM_USE_V1,
        oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
        oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    ]);
    capabilities.sort_unstable();
    capabilities.dedup();
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &capabilities)
            .ok_or("Make Believe warehouse capabilities")?;
    Ok(())
}

async fn use_cargo_crate(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult<oteryn_protocol_oteryn::world_object::UseDisposition> {
    use super::questpc8_authored_programmes_fixtures::{object_target, use_target};
    use crate::map::overlay::TilePos;

    let position = TilePos {
        x: CARGO_CRATE.x,
        y: CARGO_CRATE.y,
        floor: CARGO_CRATE.floor,
    };
    let target = object_target(owner, position, 1)?;
    let command = admitted.continuity.next_command_id;
    use_target(owner, admitted, command, &target).await
}

async fn verify_crate_disguise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    actor: crate::foundation::ExactActorRef,
) -> TestResult {
    use super::classic_quests_fixtures::travel;
    use super::quest_world_callbacks_fixtures::{
        local, native_journal_description_and_resume, pin_scenario_future,
    };
    use super::questpc8_authored_programmes_fixtures::step;
    use crate::gameplay_transport::actor_spell::{
        SpellCastIntent, SpellTarget, condition_gated_cast,
    };
    use crate::gameplay_transport::connection::FreshAdmissionAuthority;
    use oteryn_gameplay_domain::domain::condition::ConditionGate;
    use oteryn_gameplay_foundation::foundation::condition::TemporaryDisplayedAppearance;
    use oteryn_protocol_oteryn::world_object::UseDisposition;
    use oteryn_protocol_oteryn::world_spatial::StepDirection;

    warehouse_capabilities(owner, admitted)?;
    let healing = SpellCastIntent {
        spell: std::num::NonZeroU32::new(3).ok_or("light healing index")?,
        target: SpellTarget::None,
        aim_at_target: false,
    };
    assert!(
        owner
            .spells
            .source_indexed(healing.spell)
            .is_some_and(|(spell, _)| !spell.aggressive)
    );

    travel(owner, admitted, BOARDING_APPROACH).await?;
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, StepDirection::East).await?;
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        local(BOARDING_APPROACH),
        "boarding refuses the player without the live crate disguise"
    );
    travel(owner, admitted, STOREHOUSE).await?;

    assert_eq!(
        use_cargo_crate(owner, admitted).await?,
        UseDisposition::Committed
    );
    {
        let (runtime, spell) = owner.quest_turn_with(&owner.states.spell_states).await;
        let player = spell
            .get(&runtime, actor, admitted.game_session_id)
            .ok_or("disguised player")?;
        let conditions = player.owned_conditions();
        let now = owner.owner_now().get();
        assert_eq!(
            conditions.spell_cast_gate(true, now),
            Err(ConditionGate::Powerless)
        );
        assert_eq!(
            condition_gated_cast(
                &runtime,
                &spell,
                owner.spells,
                actor,
                admitted.game_session_id,
                &healing,
                owner.owner_now(),
            ),
            Some(ConditionGate::Powerless)
        );
        assert!(conditions.speed_delta_at(now) < 0);
        let Some(TemporaryDisplayedAppearance::Item(crate_outfit)) =
            conditions.displayed_temporary_appearance_at(now)
        else {
            return Err("published cargo crate appearance was not applied".into());
        };
        assert_eq!(crate_outfit.definition_key(), "oteryn:item.tibia.i2471");
    }
    let journal = native_journal_description_and_resume(
        owner, admitted, "Make Believe", "Venore Storehouse", false,
    ).await?;
    assert!(journal.contains("disguised as a cargo crate"), "{journal}");

    travel(owner, admitted, BOARDING_APPROACH).await?;
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, StepDirection::East).await?;
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        local(SHIP_HOLD)
    );
    let session = admitted.game_session_id;
    let (held, _) = owner.paced_step(actor, session, StepDirection::West).await;
    assert_eq!(
        held.disposition,
        oteryn_protocol_oteryn::world_spatial::StepDisposition::Rejected
    );
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        local(SHIP_HOLD)
    );

    let shutdown = oteryn_foundation::CancellationToken::new();
    let wait = async {
        let result = tokio::time::timeout(std::time::Duration::from_secs(12), async {
            let mut poll = tokio::time::interval(std::time::Duration::from_millis(100));
            loop {
                let at = owner
                    .runtime
                    .lock()
                    .await
                    .read_actor_position(actor)
                    .map_err(debug)?
                    .position();
                if at == local(SALGADORA_DOCK) {
                    return Ok::<(), Box<dyn std::error::Error>>(());
                }
                poll.tick().await;
            }
        })
        .await;
        shutdown.cancel();
        result?
    };
    let ((), arrived) = tokio::join!(
        pin_scenario_future(|| owner.run_source_owner_cycles(&shutdown)),
        wait
    );
    arrived?;
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, StepDirection::West).await?;
    {
        let (runtime, spell) = owner.quest_turn_with(&owner.states.spell_states).await;
        assert_eq!(
            runtime
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
            local(SALGADORA_PLANK)
        );
        let player = spell
            .get(&runtime, actor, admitted.game_session_id)
            .ok_or("arrived player")?;
        let conditions = player.owned_conditions();
        let now = owner.owner_now().get();
        assert_eq!(conditions.spell_cast_gate(true, now), Ok(()));
        assert_eq!(
            condition_gated_cast(
                &runtime,
                &spell,
                owner.spells,
                actor,
                admitted.game_session_id,
                &healing,
                owner.owner_now(),
            ),
            None
        );
        assert_eq!(conditions.speed_delta_at(now), 0);
        assert_eq!(conditions.displayed_temporary_appearance_at(now), None);
    }
    let journal = native_journal_description_and_resume(
        owner, admitted, "Make Believe", "Venore Storehouse", true,
    ).await?;
    assert!(journal.contains("You boarded the supply ship"), "{journal}");
    Ok(())
}

async fn verify_warehouse_hazards(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    wayland: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
) -> TestResult {
    use super::classic_quests_fixtures::{talk, travel};
    use super::quest_world_callbacks_fixtures::{
        input_item, local, native_journal_description_and_resume,
    };
    use super::questpc8_authored_programmes_fixtures::step;
    use oteryn_gameplay_quests::quest::world_callbacks::Offering;
    use oteryn_protocol_oteryn::world_object::UseDisposition;
    use oteryn_protocol_oteryn::world_spatial::StepDirection;

    warehouse_capabilities(owner, admitted)?;
    let actor = admitted.runtime_actor.ok_or("warehouse player")?;
    for (index, x) in [32953, 32954].into_iter().enumerate() {
        assert_eq!(
            use_cargo_crate(owner, admitted).await?,
            UseDisposition::Committed
        );
        travel(owner, admitted, Position { x, ..STOREHOUSE }).await?;
        let command = admitted.continuity.next_command_id;
        step(owner, admitted, command, StepDirection::South).await?;
        {
            let (runtime, spell) = owner.quest_turn_with(&owner.states.spell_states).await;
            assert_eq!(
                runtime
                    .read_actor_position(actor)
                    .map_err(debug)?
                    .position(),
                local(Position {
                    x: WAYLAND.x - 1,
                    ..WAYLAND
                })
            );
            assert_eq!(
                spell
                    .get(&runtime, actor, admitted.game_session_id)
                    .ok_or("caught player")?
                    .owned_conditions()
                    .displayed_temporary_appearance_at(owner.owner_now().get()),
                None
            );
        }
        let journal = native_journal_description_and_resume(
            owner,
            admitted,
            "Make Believe",
            "Return to the Storehouse",
            false,
        )
        .await?;
        assert!(journal.contains("pay 500 gold"), "{journal}");
        let first = 3450 + u64::try_from(index)? * 4;
        talk(owner, admitted, wayland, first, "hi").await?;
        let offer = talk(owner, admitted, wayland, first + 1, "infiltration").await?;
        assert!(
            offer.iter().any(|line| line.contains("You have returned")),
            "{offer:?}"
        );
        let quote = talk(owner, admitted, wayland, first + 2, "yes").await?;
        assert!(
            quote.iter().any(|line| line.contains("500 gold")),
            "{quote:?}"
        );
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "retry fence")?
            .ok_or("retry player")?;
        input_item(
            owner,
            fence.item_fence(),
            &Offering {
                position: WAYLAND,
                item: "oteryn:item.tibia.i3035".into(),
                count: 5,
            },
            840 + u64::try_from(index)?,
            true,
        )
        .await?;
        let paid = talk(owner, admitted, wayland, first + 3, "yes").await?;
        assert!(
            paid.iter()
                .any(|line| line.contains("arrangements are made")),
            "{paid:?}"
        );
        let fees: Vec<i64> = sqlx::query_scalar(
            "SELECT fee_gold_units FROM game_quest_reward_fees ORDER BY fee_gold_units",
        )
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(fees, vec![500; index + 1]);
        let command = admitted.continuity.next_command_id;
        step(owner, admitted, command, StepDirection::North).await?;
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
            local(STOREHOUSE)
        );
    }
    assert_eq!(
        use_cargo_crate(owner, admitted).await?,
        UseDisposition::Committed
    );
    Ok(())
}

// Keep the actual gameplay writes and restore the exact definition pin they
// would have carried on origin/staging (8da51e1ce).
pub(super) async fn restore_staging_pin(h: &Harness, quest: &str, hash: &str) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let state = sqlx::query(
        "UPDATE game_character_quest_states SET definition_hash=decode($2,'hex')
         WHERE quest_key=$1 AND completed_character_revision IS NULL",
    )
    .bind(quest)
    .bind(hash)
    .execute(&mut *tx)
    .await?;
    assert_eq!(state.rows_affected(), 1);
    let receipts = sqlx::query(
        "UPDATE game_character_quest_receipts SET definition_hash=decode($2,'hex')
         WHERE quest_key=$1",
    )
    .bind(quest)
    .bind(hash)
    .execute(&mut *tx)
    .await?;
    assert!(receipts.rows_affected() > 0);
    tx.commit().await?;
    Ok(())
}
