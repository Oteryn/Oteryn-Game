//! Porgol’s camp entry, readable account and one-shot equipment cache.
use std::sync::Arc;

use super::fixture::{Harness, debug};
use super::reward_journey_fixtures::{admit, assert_hidden_journal, object, reconnect};
use super::{Dependencies, TestResult};
use crate::foundation::ChannelContentPin;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::gameplay_transport::last_position::AdmissionPosition;
use crate::gameplay_transport::quest_log::QuestLogLines;
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state, log::loader::load_embedded_quest_log,
};
use oteryn_protocol_oteryn::chat::{
    CAPABILITY_CHAT_SYSTEM_MESSAGE_V1, CAPABILITY_CHAT_V1, ChatLine,
};
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, UseDisposition, decode_use_result, encode_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::StepDirection;

const NAME: &str = "iron_helmet_full_journey";
const QUEST: &str = "oteryn:quest.iron_helmet_quest";
const CLAIM: &str = "oteryn:reward-claim.kv.ironhelmet";
const ENTRY: &str = "m01b/iron-helmet/s1/ironhelmet";
const READABLE: &str = "iron-helmet-porgol-account";

#[test]
fn iron_helmet_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, NAME, false, false).await?;
        eprintln!("POSTGRES_CASE_STARTED {NAME}");
        super::kill_reward_e2e_fixtures::scenario_thread::with_fixture(h, play).await
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

async fn play(h: &Harness) -> TestResult {
    let mut chests = super::quest_catalogue_chests_fixtures::cases()?
        .into_iter()
        .filter(|chest| chest.claim == CLAIM);
    let chest = chests.next().ok_or("Iron Helmet claim")?;
    assert!(chests.next().is_none());
    let (x, y, floor) = chest.position;
    let entry = super::quest_world_callbacks_fixtures::callback(ENTRY)?;
    let entry_tile = entry
        .selector
        .native
        .ok_or("native Porgol camp entry")?
        .position;
    let account = super::quest_world_callbacks_fixtures::callback(READABLE)?;
    let book = account.selector.position.ok_or("Porgol account position")?;
    let appearance = account
        .selector
        .appearance
        .ok_or("Porgol account appearance")?;
    let start = TilePos {
        x: entry_tile.x + 1,
        y: entry_tile.y,
        floor: entry_tile.floor,
    };

    let request = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &activation).await?;
    let generation = controller.active().ok_or("production generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let world = super::source_world_crop::world(
        TilePos {
            x: book.x,
            y: book.y,
            floor,
        },
        start,
        start,
        native,
    )?;
    let target = object(
        &world,
        TilePos { x, y, floor },
        chest.appearance,
        Some(chest.unique),
    )?;
    let book = object(
        &world,
        TilePos {
            x: book.x,
            y: book.y,
            floor: book.floor,
        },
        appearance,
        None,
    )?;

    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        activation.activation_sequence(),
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        activation.frame_binding().digest(),
        world.map_revision_digest(),
        (
            i32::from(start.x),
            i32::from(start.y),
            -i16::from(start.floor),
        ),
    );
    let deps = Dependencies::with_content(
        pin,
        activation.qualified_room().clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    let source = load_embedded_quest_state("content-1").map_err(debug)?;
    let log = load_embedded_quest_log(&source)?.content;
    let journal_index = log
        .active()
        .quests()
        .iter()
        .position(|quest| quest.key == QUEST);
    owner.quest_catalogue = Some(Arc::new(source.catalogue().clone()));
    owner.quest_log_content = Some(QuestLogLines::new(log).ok_or("quest journal")?);

    let mut admitted = deps.admitted;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[
            4,
            6,
            CAPABILITY_CHAT_V1,
            13,
            15,
            16,
            CAPABILITY_CHAT_SYSTEM_MESSAGE_V1,
        ],
    )
    .ok_or("journey capabilities")?;
    assert!(matches!(
        admit(&owner, &mut admitted, &request).await?,
        AdmissionPosition::FirstLogin
    ));
    let character = admitted
        .item_fence
        .ok_or("original item fence")?
        .character_id;
    let backpack = async || -> TestResult<_> {
        h.root
            .read_character_backpack(&authority, character)
            .await
            .map_err(debug)?
            .ok_or_else(|| "admission backpack".into())
    };
    let claims = async || -> TestResult<Vec<String>> {
        Ok(sqlx::query_scalar("SELECT claim_production_key FROM game_reward_claims WHERE character_id=$1::uuid ORDER BY claim_production_key LIMIT 2")
            .bind(crate::gameplay_transport::canonical_uuid(character.as_bytes()))
            .fetch_all(&h.pool).await?)
    };

    let before = backpack().await?;
    assert!(claims().await?.is_empty());
    let initial = h
        .root
        .read_character_quest_state(&authority, character)
        .await
        .map_err(debug)?;
    assert!(!initial.states().contains_key(QUEST));
    assert_hidden_journal(&owner, &mut admitted, journal_index).await?;
    super::annihilator_route_fixtures::step(&mut owner, &mut admitted, StepDirection::West).await?;
    let approach = super::full_world_support::position(&owner, deps.actor).await?;
    assert_eq!(
        approach,
        super::quest_world_callbacks_fixtures::local(entry_tile)
    );
    let camp = h
        .root
        .read_character_quest_state(&authority, character)
        .await
        .map_err(debug)?;
    for storage in &entry.storage {
        assert_eq!(camp.tracks().get(&storage.track), Some(&storage.set));
    }
    assert!(!camp.states().get(QUEST).ok_or("camp progress")?.completed);
    assert_hidden_journal(&owner, &mut admitted, journal_index).await?;

    let (results, feedback) = super::parameter_spell_fixtures::exchange(
        &owner,
        &mut admitted,
        &[(
            COMMAND_TYPE_USE_INTENT,
            encode_use_intent(&book).map_err(debug)?,
        )],
        false,
        true,
    )
    .await?;
    let [(status, payload)] = results.as_slice() else {
        return Err("expected exactly one Porgol book response".into());
    };
    assert_eq!(*status, oteryn_protocol_oteryn::CommandStatus::Accepted);
    assert_eq!(
        decode_use_result(payload).map_err(debug)?,
        UseDisposition::Committed
    );
    let message = account
        .success_message
        .ok_or("authored Porgol account text")?;
    assert!(
        feedback.contains(&ChatLine::System {
            text: message.clone()
        }),
        "{feedback:?}"
    );
    assert!(claims().await?.is_empty());
    assert_eq!(backpack().await?, before);
    assert_hidden_journal(&owner, &mut admitted, journal_index).await?;

    assert_eq!(
        super::annihilator_route_fixtures::use_target(&mut owner, &mut admitted, &target).await?,
        UseDisposition::Committed
    );
    let rewarded = backpack().await?;
    let mut added = rewarded
        .entries
        .iter()
        .filter(|entry| !before.entries.contains(entry));
    let loot = &added.next().ok_or("reward bag minted into backpack")?.item;
    assert_eq!(loot.definition.production_key, chest.root);
    assert_eq!(loot.quantity, chest.quantity);
    assert!(added.next().is_none());
    assert_eq!(rewarded.entries.len(), before.entries.len() + 1);
    assert_eq!(rewarded.backpack, before.backpack);
    let contents = async || -> TestResult<Vec<(String, i64, i32)>> {
        Ok(sqlx::query_as("SELECT i.definition_production_key,i.quantity,COALESCE(k.key_number,0)
            FROM game_item_nested_entries e JOIN game_item_instances i USING(item_instance_id)
            LEFT JOIN game_item_keys k USING(item_instance_id)
            WHERE e.parent_item_instance_id=encode($1,'hex')::uuid ORDER BY e.placement_ordinal LIMIT 21")
            .bind(loot.item_instance_id.as_slice()).fetch_all(&h.pool).await?)
    };
    let check_letter = async || -> TestResult {
        let letters: Vec<String> = sqlx::query_scalar(
            "SELECT t.text FROM game_item_nested_entries e
            JOIN game_item_texts t USING(item_instance_id)
            WHERE e.parent_item_instance_id=encode($1,'hex')::uuid LIMIT 2",
        )
        .bind(loot.item_instance_id.as_slice())
        .fetch_all(&h.pool)
        .await?;
        let [letter] = letters.as_slice() else {
            return Err("expected one written account in the reward".into());
        };
        assert_eq!(
            letter.split_whitespace().collect::<Vec<_>>().join(" "),
            message
        );
        Ok(())
    };
    assert!(message.starts_with("Dear Muriel!") && message.ends_with("Your friend, Arcian"));
    assert_eq!(contents().await?, chest.contents);
    check_letter().await?;
    assert_eq!(claims().await?, [CLAIM]);

    // The donor's per-character once claim is the completion marker for this reward-only quest.
    let complete = h
        .root
        .read_character_quest_state(&authority, character)
        .await
        .map_err(debug)?;
    assert_eq!(complete.states(), camp.states());
    assert_eq!(complete.tracks(), camp.tracks());
    assert_hidden_journal(&owner, &mut admitted, journal_index).await?;
    let actor = reconnect(&owner, &mut admitted, h).await?;
    assert_eq!(
        super::full_world_support::position(&owner, actor).await?,
        approach
    );
    let restored = h
        .root
        .read_character_quest_state(&authority, character)
        .await
        .map_err(debug)?;
    assert_eq!(restored.states().get(QUEST), complete.states().get(QUEST));
    assert_eq!(restored.tracks(), complete.tracks());
    assert_hidden_journal(&owner, &mut admitted, journal_index).await?;
    assert_eq!(backpack().await?, rewarded);
    assert_eq!(contents().await?, chest.contents);
    check_letter().await?;
    assert_eq!(claims().await?, [CLAIM]);

    assert_eq!(
        super::annihilator_route_fixtures::use_target(&mut owner, &mut admitted, &target).await?,
        UseDisposition::NothingToUse
    );
    assert_eq!(backpack().await?, rewarded);
    assert_eq!(contents().await?, chest.contents);
    check_letter().await?;
    assert_eq!(claims().await?, [CLAIM]);
    Ok(())
}
