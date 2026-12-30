//! Pilgrimage advances only in order and retains its completion after a cold quest load.

use super::classic_quests_fixtures::{install_with_offsets, talk, talk_expecting};
use super::fixture::{Harness, debug, id, run};
use super::quest_blessing_purchase_fixtures::{allow_regular_blessings, seed_purse, total_gold};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_progression::INITIAL_CHARACTER_LEVEL;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::starter_grant::StarterTemplate;
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_quests::quest::authored_bindings::{Bindings, Trigger};
use oteryn_gameplay_quests::quest::loader::load_embedded_quest_state;
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use std::sync::Arc;

const REVISION: &str = "content-1";

#[test]
fn r4_d01_pilgrimage_of_ashes_ordered_completion_and_cold_replay() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("pilgrimage-cold-replay", || {
        run(async |admin| {
            let h = Harness::create_quest_reward(admin, "pilgrimage_cold_replay", false).await?;
            let result = exercise(&h).await;
            h.cleanup().await?;
            result?;
            println!(
                "POSTGRES_CASE_COMPLETED r4_d01_pilgrimage_of_ashes_ordered_completion_and_cold_replay"
            );
            Ok(())
        })
    })
}

async fn exercise(h: &Harness) -> TestResult {
    let bindings = Bindings::parse_documents(&[include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/authored-bindings/qmech-m01c-pilgrimage.json"
    ))])?;
    let quest = bindings.quests.first().ok_or("pilgrimage quest")?;
    let callbacks = quest
        .stages
        .iter()
        .map(|stage| match &stage.trigger {
            Trigger::NpcDialogue {
                callback,
                alternatives,
            } if alternatives.is_empty() || (stage.key == "s1" && alternatives.len() == 2) => {
                Ok(callback)
            }
            _ => Err("expected unambiguous NPC dialogue"),
        })
        .collect::<Result<Vec<_>, _>>()?;
    let (terminal, visits) = callbacks.split_last().ok_or("terminal callback")?;
    let reward = terminal.give.as_ref().ok_or("terminal reward")?;
    let track = quest.tracks.first().ok_or("route track")?;

    prepare_current_session(h).await?;
    allow_regular_blessings(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, REVISION)?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native generation")?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &pin).await?;
    let room = pin.qualified_room().clone();
    let start = pin.entry_start();
    let deps = Dependencies::with_content_and_capacity(
        pin.into_channel_pin(),
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        visits.len() + 1,
    )?;
    deps.runtime
        .lock()
        .await
        .initialize_pinned_test_position(
            deps.actor,
            crate::foundation::MovementLocalPosition {
                x: start.x,
                y: start.y,
                floor: start.floor,
            },
        )
        .map_err(debug)?;
    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let lowered = load_embedded_quest_state(REVISION).map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.quest_catalogue = Some(Arc::new(lowered.catalogue().clone()));
    owner.premium_coordinator = Some(&premium);
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("quest session")?;
    admitted.item_fence = Some(fence.item_fence());
    let keys: [&str; 7] = visits
        .iter()
        .map(|callback| callback.npc.as_str())
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| "seven registered pilgrimage visits")?;
    // This scenario uses the native entry room's unsigned placement origin.
    let offsets = [(1, 0), (2, 0), (0, 1), (1, 1), (2, 1), (0, 2), (1, 2)];
    let actors = install_with_offsets(&owner, &admitted, keys, Some(offsets)).await?;

    let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &NativeItemWeights(native),
            &StarterTemplate {
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_premium(id(40), admitted.game_session_id);
    owner.admit_quest_session(&admitted).await;

    let character = fence.character_id.as_bytes();
    let initial = outcome(h, character, &quest.quest, &track.key, &reward.item).await?;
    // Fandom's transcript names the marked stops. Coordinates come from
    // the corresponding retained NPC placements, including both temples.
    let marks = async || -> TestResult<Vec<(i32, i32, i16)>> {
        Ok(sqlx::query_as(
            "SELECT x,y,floor FROM game_character_quest_map_marks
            WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2
            ORDER BY committed_character_revision,source_key",
        )
        .bind(character)
        .bind(&quest.quest)
        .fetch_all(&h.pool)
        .await?)
    };
    let expected = [
        (32345, 32363, -6),
        (32358, 31688, -6),
        (32643, 31969, -12),
        (32650, 31894, -11),
        (33327, 31882, -7),
    ];
    let wrong_visit = visits.get(1).ok_or("Norf visit")?;
    let wrong_actor = *actors.get(1).ok_or("Norf actor")?;
    talk(&mut owner, &admitted, wrong_actor, 1097, "hi").await?;
    super::qengine_rewards_fixtures::talk(
        &mut owner,
        &mut admitted,
        wrong_actor,
        1098,
        &wrong_visit.keywords[0],
    )
    .await?;
    assert_eq!(
        outcome(h, character, &quest.quest, &track.key, &reward.item).await?,
        initial
    );
    talk(&mut owner, &admitted, wrong_actor, 1099, "bye").await?;
    assert!(marks().await?.is_empty());
    let gold = total_gold(
        visits.iter().map(|callback| &***callback),
        INITIAL_CHARACTER_LEVEL,
    )?;
    seed_purse(h, character, &reward.item, u32::try_from(gold / 100)?).await?;
    for (visit, (callback, npc)) in visits.iter().zip(actors).enumerate() {
        let command = 1100 + u64::try_from(visit)? * 5;
        talk(&mut owner, &admitted, npc, command, "hi").await?;
        let opening = if visit == 0 {
            let question = talk(&mut owner, &admitted, npc, command + 1, "mission").await?;
            assert!(
                question[0].contains("guided Pilgrimage of Ashes"),
                "{question:?}"
            );
            let terms = talk(&mut owner, &admitted, npc, command + 2, "yes").await?;
            assert_eq!(terms.len(), 2);
            assert!(terms[0].contains("1000 gold coins less each"));
            assert!(terms[1].contains("are you still interested?"));
            let pending = outcome(h, character, &quest.quest, &track.key, &reward.item).await?;
            assert_eq!(
                (pending.0, pending.1, pending.3, pending.4),
                (0, None, 0, initial.4 + i64::try_from(gold / 100)?)
            );
            assert!(marks().await?.is_empty());
            let accepted = talk(&mut owner, &admitted, npc, command + 3, "yes").await?;
            assert!(accepted[0].contains("Whiteflower Temple"));
            accepted
        } else {
            talk(
                &mut owner,
                &admitted,
                npc,
                command + 1,
                &callback.keywords[0],
            )
            .await?
        };
        if callback.blessing_purchase.is_some() {
            // The first keyword only opens the offer; the confirmed purchase moves the route.
            let confirmation = talk(&mut owner, &admitted, npc, command + 2, "yes").await?;
            assert!(
                confirmation
                    .iter()
                    .any(|line| line.contains(&callback.reply[0])),
                "{}: {opening:?} then {confirmation:?}",
                callback.key
            );
        } else {
            assert_eq!(opening, callback.reply);
        }
        let count = [1, 2, 2, 4, 4, 5, 5][visit];
        assert_eq!(marks().await?, &expected[..count], "visit {visit}");
        talk(&mut owner, &admitted, npc, command + 4, "bye").await?;
    }
    let before = outcome(h, character, &quest.quest, &track.key, &reward.item).await?;
    assert_eq!(
        before,
        (
            track.maximum - 1,
            None,
            i64::try_from(visits.len())? + 2,
            0,
            initial.4
        )
    );

    let guide = actors[keys
        .iter()
        .position(|key| *key == terminal.npc)
        .ok_or("return NPC")?];
    let report_command = 1201;
    talk(&mut owner, &admitted, guide, report_command - 1, "hi").await?;
    assert_eq!(
        talk(
            &mut owner,
            &admitted,
            guide,
            report_command,
            &terminal.keywords[0]
        )
        .await?,
        terminal.reply,
    );
    let completed = outcome(h, character, &quest.quest, &track.key, &reward.item).await?;
    assert_eq!(completed.0, track.maximum);
    assert!(
        completed.1.is_some(),
        "final report must set durable completion"
    );
    assert_eq!(completed.2, before.2 + 1);
    assert_eq!(completed.3, 1);
    assert_eq!(completed.4, before.4 + i64::from(reward.count));
    talk_expecting(
        &mut owner,
        &admitted,
        guide,
        report_command,
        &terminal.keywords[0],
        NpcIntentDisposition::Rejected,
    )
    .await?;
    assert_eq!(
        outcome(h, character, &quest.quest, &track.key, &reward.item).await?,
        completed
    );

    owner
        .states
        .quest_sessions
        .lock()
        .map_err(|_| "quest cache")?
        .remove(&admitted.game_session_id);
    owner.admit_quest_session(&admitted).await;
    talk_expecting(
        &mut owner,
        &admitted,
        guide,
        report_command + 1,
        &terminal.keywords[0],
        NpcIntentDisposition::Rejected,
    )
    .await?;
    assert_eq!(
        outcome(h, character, &quest.quest, &track.key, &reward.item).await?,
        completed
    );
    assert_eq!(marks().await?, expected);
    Ok(())
}

async fn outcome(
    h: &Harness,
    character: &[u8],
    quest: &str,
    track: &str,
    item: &str,
) -> TestResult<(i64, Option<String>, i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT
            COALESCE((SELECT value FROM game_character_quest_tracks
                WHERE quest_key=$1 AND track_key=$2 AND character_id=encode($4,'hex')::uuid),0),
            (SELECT completed_character_revision::text FROM game_character_quest_states
                WHERE quest_key=$1 AND character_id=encode($4,'hex')::uuid),
            (SELECT count(*) FROM game_character_quest_receipts
                WHERE quest_key=$1 AND character_id=encode($4,'hex')::uuid),
            (SELECT count(*) FROM game_character_quest_receipts
                WHERE quest_key=$1 AND character_id=encode($4,'hex')::uuid AND completes),
            COALESCE((SELECT sum(items.quantity)::bigint FROM game_item_instances items
                JOIN game_item_container_entries entries USING (item_instance_id)
                WHERE items.definition_production_key=$3
                AND entries.character_id=encode($4,'hex')::uuid),0)",
    )
    .bind(quest)
    .bind(track)
    .bind(item)
    .bind(character)
    .fetch_one(&h.pool)
    .await?)
}
