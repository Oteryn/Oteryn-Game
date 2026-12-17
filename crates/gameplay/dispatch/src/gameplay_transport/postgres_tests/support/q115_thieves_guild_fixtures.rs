use super::fixture::{Harness, debug};
use super::quest_world_callbacks_fixtures::input_item;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::map::{overlay::TilePos, view::MapFacts};
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Offering};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
};

pub(super) async fn exercise(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    callback: &Callback,
    target: WorldObjectTarget,
    stage: i64,
    main_era_save: bool,
) -> TestResult {
    let native = callback.selector.native.as_ref().ok_or("Cathedral wall")?;
    let position = native.position;
    let tile = TilePos {
        x: position.x,
        y: position.y,
        floor: position.floor,
    };
    let effect = callback
        .effects
        .timed_item_placement
        .ok_or("wall note effect")?;
    let input = callback.item_on_target.as_ref().ok_or("carried note")?;
    let track = callback.storage.first().ok_or("Mission 08")?;
    let fence = admitted.item_fence.ok_or("item fence")?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(
            admitted.runtime_actor.ok_or("actor")?,
            admitted.game_session_id,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                    .map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[4, 6, 11, 15, 18],
        )
        .ok_or("USE capabilities")?;
    // The wall note owns Mission 08, so arrange its save directly, as the
    // Postman mailbox fixture does. The USE below earns its own fenced receipt.
    let catalogue = owner.quest_catalogue.as_ref().ok_or("Thieves Guild catalogue")?;
    let definition = catalogue
        .definition_hash(&callback.quest)
        .ok_or("Thieves Guild definition")?;
    let (revision, definition) = if main_era_save {
        // The published main definition at 888210d08 predates the wall note.
        let main_definition = [
            0x11, 0xc7, 0xdc, 0x44, 0xcf, 0x1e, 0x00, 0xcc, 0xd7, 0xe4, 0x07, 0x3c, 0x3c, 0xc9,
            0x33, 0xf8, 0xde, 0x33, 0x98, 0x5b, 0x56, 0x37, 0x95, 0x9e, 0x18, 0xfd, 0x93, 0xf0,
            0x76, 0xab, 0x4e, 0xac,
        ];
        assert_ne!(definition.as_slice(), main_definition.as_slice());
        ("content-main-era", main_definition)
    } else {
        (catalogue.content_revision(), definition)
    };
    let character = fence.character_id.as_bytes().as_slice();
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let state = sqlx::query(
        "INSERT INTO game_character_quest_states
         (character_id,quest_key,pinned_content_revision,definition_hash,started_character_revision,committed_character_revision)
         SELECT character_id,$2,$3,$4,character_revision,character_revision FROM game_character_roots
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character)
    .bind(&callback.quest)
    .bind(revision)
    .bind(definition.as_slice())
    .execute(&mut *tx)
    .await?;
    assert_eq!(state.rows_affected(), 1);
    let seeded = sqlx::query(
        "INSERT INTO game_character_quest_tracks
         (character_id,track_key,quest_key,value,committed_character_revision)
         SELECT character_id,$2,$3,$4,character_revision FROM game_character_roots
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character)
    .bind(&track.track)
    .bind(&callback.quest)
    .bind(stage)
    .execute(&mut *tx)
    .await?;
    assert_eq!(seeded.rows_affected(), 1);
    tx.commit().await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let quantity = async || -> TestResult<Vec<sqlx::types::Uuid>> {
        Ok(sqlx::query_scalar(
            "SELECT item_instance_id FROM game_item_instances
             WHERE lifecycle=1 AND definition_production_key=$1 ORDER BY item_instance_id",
        )
        .bind(&input.item)
        .fetch_all(&h.pool)
        .await?)
    };
    let offering = Offering {
        position: oteryn_gameplay_quests::quest::world_callbacks::Position {
            x: position.x - 1,
            ..position
        },
        item: input.item.clone(),
        count: input.count,
    };
    input_item(owner, fence, &offering, 580, true).await?;
    let first = quantity().await?;
    assert_eq!(first.len(), 1);
    input_item(owner, fence, &offering, 581, true).await?;
    let before = quantity().await?;
    assert_eq!(before.len(), 2);

    let reference = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", &input.item, "definition-r1"))
        .ok_or("selected note definition")?;
    let map = owner.bundle_map().ok_or("Cathedral map")?;
    assert!(map.facts.movement_items(tile).is_empty());
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with_map_item: Some(MapUseTarget::Object(target)),
        use_with: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    let before_use = owner.owner_now().get();
    // The backpack view lists its newest entry first. Select the second note,
    // not the lowest instance id that an unselected debit would take.
    let (_, result, _) = super::item_craft_fixtures::exchange_selected(
        owner,
        admitted,
        admitted.continuity.next_command_id,
        &payload,
        Some(reference),
        0,
    )
    .await?;
    let value: i64 =
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(&track.track)
            .fetch_one(&h.pool)
            .await?;
    if stage == track.minimum {
        assert_eq!(result, UseDisposition::Committed);
        assert_eq!(value, track.set);
        assert_eq!(quantity().await?, first);
        let items = map.facts.movement_items(tile);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].facts.appearance_id, effect.appearance);
        assert!(!items[0].facts.pickupable);
        let due = map
            .facts
            .next_movement_decay_time()
            .ok_or("wall note deadline")?;
        let lifetime = u64::from(effect.lifetime_ms) * 1_000;
        assert!((before_use + lifetime..=owner.owner_now().get() + lifetime).contains(&due));
        assert_eq!(map.facts.expire_movement_items(due - 1), 0);
        assert_eq!(map.facts.expire_movement_items(due), 1);
        assert!(map.facts.movement_items(tile).is_empty());
    } else {
        assert_eq!(result, UseDisposition::Rejected);
        assert_eq!(value, stage);
        assert_eq!(quantity().await?, before);
        assert!(map.facts.movement_items(tile).is_empty());
        assert!(map.facts.next_movement_decay_time().is_none());
    }
    eprintln!("POSTGRES_EXECUTED {} at stage {stage}", callback.key);
    Ok(())
}
