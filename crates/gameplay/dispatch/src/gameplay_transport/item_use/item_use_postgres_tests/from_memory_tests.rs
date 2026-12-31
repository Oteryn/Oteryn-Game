//! Food and potions through the real command loop while no save runs at all.
use super::*;
use crate::durability::channel_batch::{
    ChannelSave, ChannelStore, DurableChannelStore, GROUP_TIME, LastSaves, OpenFailure,
    SaveOutcome, SaveSession,
};
use crate::gameplay_transport::channel_journal::{ChannelJournal, RunEnd};
use crate::gameplay_transport::container_view::ContainerObservation;
use crate::gameplay_transport::item_move::{LoopMove, LoopMoveRefusal, LoopMoveResult, LoopTarget};
use crate::gameplay_transport::item_view::{ItemViewContinuity, SessionItemView};
use crate::gameplay_transport::last_position::AdmissionPosition;
use oteryn_foundation::CancellationToken;
use oteryn_protocol_oteryn::item_look::ItemLookResult;
use oteryn_protocol_oteryn::presentation::PresentationEventKind;
use oteryn_protocol_oteryn::world_object::{UseIntent, UseTarget, encode_item_use_intent};

/// The store of the node. It notes of each save with item actions how many it was given, how many
/// it wrote, and how long that took.
struct Noted<'a, 'f, 's> {
    store: DurableChannelStore<'a, 'f, 's>,
    saves: std::sync::Mutex<Vec<(usize, usize, Duration)>>,
}

impl ChannelStore for Noted<'_, '_, '_> {
    fn streams(&self) -> usize {
        self.store.streams()
    }

    fn lost_at(&self) -> &'static str {
        self.store.lost_at()
    }

    async fn open(
        &self,
        scope: crate::foundation::RuntimeScopeRefV1,
        generation: crate::foundation::ScopeOwnershipGeneration,
        deadline: tokio::time::Instant,
    ) -> Result<LastSaves, OpenFailure> {
        self.store.open(scope, generation, deadline).await
    }

    async fn save(&self, save: &ChannelSave, deadline: tokio::time::Instant) -> SaveOutcome {
        let sent = tokio::time::Instant::now();
        let outcome = self.store.save(save, deadline).await;
        if let SaveOutcome::Saved(saved) = &outcome
            && !save.items.is_empty()
            && let Ok(mut saves) = self.saves.lock()
        {
            saves.push((save.items.len(), saved.items, sent.elapsed()));
        }
        outcome
    }
}

async fn findings(harness: &Harness) -> TestResult<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT item_instance_id::text || ' ' || finding FROM game_item_custody_findings() ORDER BY 1",
    )
    .fetch_all(&harness.pool)
    .await?)
}

async fn quantities(harness: &Harness) -> TestResult<[i64; 2]> {
    let mut found = [0; 2];
    for (seed, quantity) in [100, 110].into_iter().zip(&mut found) {
        *quantity = sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(id(seed).as_slice())
            .fetch_one(&harness.pool)
            .await?;
    }
    Ok(found)
}

pub(super) async fn verify(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    admitted: AdmittedSession,
    keys: [&str; 2],
    index: &crate::content::item_ref::ItemDefinitionIndex,
) -> TestResult {
    let fence = admitted.item_fence.ok_or("item fence")?;
    let session = SaveSession::of(&fence);
    owner
        .open_list(true)
        .await
        .ok_or("one list for one Channel")?;
    let journal = Arc::clone(owner.states.journal.get().ok_or("the list is on")?);
    // A node records its active Content before it opens a Channel, and a saved move proves it.
    let content = owner.runtime.lock().await.content_pin().clone();
    let scope = [owner.world_id.as_bytes(), owner.channel_id.as_bytes()];
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(scope[0].as_slice()).bind(scope[1].as_slice()).execute(&harness.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
        .bind(scope[0].as_slice()).bind(scope[1].as_slice())
        .bind(content.server_artifact_digest().as_slice())
        .bind(content.client_artifact_digest().as_slice())
        .bind(content.frame_binding_digest().as_slice()).execute(&harness.pool).await?;
    let actor = admitted.runtime_actor.ok_or("wire actor")?;
    let played = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "gameplay fence")?
        .ok_or("current character")?;
    assert!(owner.track_restored(
        admitted.game_session_id,
        actor,
        &AdmissionPosition::FirstLogin,
        played,
    ));
    // Back from a House: no fence in memory tells the new lease. The next round reads it, and
    // the place is in the list before the player used anything.
    let mut elsewhere = owner
        .respawn_last_position(actor)
        .await
        .ok_or("a living player")?
        .record;
    elsewhere.cell.x += 1;
    let game_session = admitted.game_session_id;
    assert!(
        owner
            .states
            .last_positions
            .transferred(game_session, game_session, actor, &elsewhere)
    );
    assert_eq!(journal.session_of(game_session), None);
    owner.record_positions(&journal).await;
    assert_eq!(journal.session_of(game_session), Some(session));
    assert_eq!(harness.count("game_character_last_positions").await?, 0);
    // The join binds this lease; using food or a potion from memory asks for it.
    let lease = crate::foundation::CharacterLease::new(
        crate::foundation::CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
        fence.character_lease_generation,
    )
    .map_err(debug)?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(actor, fence.game_session_id, lease)
        .map_err(debug)?;
    owner.refresh_potion_bonuses().await;
    let before = findings(harness).await?;
    let mut payloads = Vec::new();
    for key in keys {
        let definition = index
            .definition_ref("Item", key, index.revision(key).ok_or("item revision")?)
            .ok_or("wire definition")?;
        payloads.push(
            encode_item_use_intent(&UseIntent {
                target: UseTarget::ItemByDefinition(definition),
                use_with: None,
                use_with_map_item: None,
                use_with_position: None,
            })
            .map_err(debug)?,
        );
    }
    let committed =
        oteryn_protocol_oteryn::world_object::encode_use_result(UseDisposition::Committed)
            .map_err(debug)?;

    owner.states.chat.admit(
        game_session,
        "Eater",
        oteryn_simulation_determinism::SemanticTimeMicros::from_micros(1),
    );
    // Nothing saves here, so an answer that waited for a commit would never come.
    let (retained, output) =
        wire_dispatch::exchange_retained(owner, admitted, (1..).zip(&payloads)).await?;
    assert_eq!(
        wire_results(&output)?,
        [
            (1, CommandStatus::Accepted, committed.clone()),
            (2, CommandStatus::Accepted, committed.clone()),
        ]
    );
    assert_eq!(harness.count("game_item_use_records").await?, 0);
    assert_eq!(quantities(harness).await?, [3, 2], "nothing is saved yet");
    let left = |journal: &ChannelJournal| -> TestResult<Vec<u32>> {
        let carried = journal.carried(session).ok_or("memory knows the items")?;
        Ok([100, 110]
            .iter()
            .map(|seed| {
                carried
                    .nested
                    .iter()
                    .find(|(_, entry)| entry.item.item_instance_id == id(*seed))
                    .map_or(0, |(_, entry)| entry.item.quantity)
            })
            .collect())
    };
    assert_eq!(left(&journal)?, [2, 1]);

    // The answer was lost and the same command comes again.
    let definition = match oteryn_protocol_oteryn::world_object::decode_use_intent_target(
        &admitted.continuity.selected_capabilities.to_vec(),
        payloads.last().ok_or("potion")?,
    )
    .map_err(debug)?
    .target
    {
        UseTarget::ItemByDefinition(definition) => definition,
        _ => return Err("a hotkey".into()),
    };
    let again = owner
        .use_from_memory(
            actor,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: 2,
                item_fence: retained.item_fence,
            },
            from_memory::CarriedUse::Definition(definition),
        )
        .await
        .ok_or("memory answers its own command")?;
    assert_eq!(again.disposition, UseDisposition::Committed);
    assert_eq!(left(&journal)?, [2, 1], "a repeated command uses nothing");
    // The food said its word and the potion showed its effect, each once.
    let said: Vec<_> = owner
        .states
        .chat
        .drain(game_session)
        .into_iter()
        .filter_map(|line| match line {
            oteryn_protocol_oteryn::chat::ChatLine::Local { text, .. } => Some(text),
            _ => None,
        })
        .collect();
    let word = oteryn_gameplay_items::food_words::food_words(keys[0]).ok_or("a spoken food")?;
    assert_eq!(said, [word]);
    let cues = {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        states
            .sounds
            .observe(&runtime, actor, game_session, 0, true)
            .ok_or("the player sees the cues")?
            .1
    };
    let shown: Vec<_> = cues
        .iter()
        .filter_map(|event| match event.kind {
            PresentationEventKind::MagicEffect { effect_id, .. } => Some(("effect", effect_id)),
            PresentationEventKind::Sound { cue_id, .. } => Some(("sound", cue_id)),
            _ => None,
        })
        .collect();
    assert_eq!(shown, [("sound", 2803), ("effect", 13), ("sound", 2787)]);

    // The food comes out of the nested bag while its use is not saved either. A move from
    // memory changes the place that the next action starts from.
    let command = |command_id| UseCommand {
        game_session_id: admitted.game_session_id,
        command_id,
        item_fence: retained.item_fence,
    };
    let out = LoopMove {
        item: ItemKey::Instance(id(100)),
        count: None,
        target: LoopTarget::MainBackpack,
        slot: None,
    };
    assert_eq!(
        owner.move_from_memory(actor, command(3), out).await,
        Some(LoopMoveResult::Committed)
    );
    assert!(owner.moved_from_memory(actor, command(3)).await);
    assert!(!owner.moved_from_memory(actor, command(4)).await);
    let carried = journal.carried(session).ok_or("memory knows the items")?;
    let backpack = carried.backpack.as_ref().ok_or("main backpack")?;
    let mut held: Vec<_> = backpack
        .entries
        .iter()
        .map(|entry| entry.item.item_instance_id)
        .collect();
    held.retain(|item| ![id(80), id(100)].contains(item));
    assert_eq!(backpack.entries.len(), 3, "the bag, the food and the flask");
    assert_eq!(held.len(), 1, "the potion left one empty flask");
    assert_eq!(
        owner.move_from_memory(actor, command(3), out).await,
        Some(LoopMoveResult::Committed),
        "the lost answer comes again"
    );
    assert!(Arc::ptr_eq(
        &carried,
        &journal.carried(session).ok_or("memory knows the items")?
    ));
    // A look and the open bag show what memory knows. The database still has one food more, and
    // it lies in the inner bag there.
    let mut views = SessionItemView::resume(ItemViewContinuity::default());
    let from_memory::Remembered::Known(shown) = owner
        .remembered_inventory(admitted.game_session_id, &views)
        .await
    else {
        return Err("memory shows the backpack".into());
    };
    views.snapshot(shown, None).map_err(debug)?;
    let handle = views
        .table()
        .handle(&ItemKey::Instance(id(100)))
        .ok_or("the food has a handle")?;
    let looked = owner
        .look_item(
            actor,
            admitted.game_session_id,
            retained.item_fence,
            &views,
            handle,
        )
        .await;
    let food = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .and_then(|native| native.item_policy(keys[0], index.revision(keys[0])?))
        .ok_or("food policy")?;
    let two = NonZeroU32::new(2).ok_or("two")?;
    assert_eq!(
        looked.result,
        ItemLookResult::Text(
            oteryn_gameplay_items::look::item_text(&food.record().semantics, two, -1)
                .ok_or("food description")?
        )
    );
    let Some(ContainerObservation::Container { entries, .. }) = owner
        .observe_container(actor, retained.item_fence, ItemKey::Instance(id(90)))
        .await
    else {
        return Err("the inner bag opens".into());
    };
    assert!(
        entries
            .iter()
            .all(|entry| entry.key != ItemKey::Instance(id(100)))
    );
    assert!(
        Arc::ptr_eq(
            &carried,
            &journal.carried(session).ok_or("memory knows the items")?
        ),
        "a look changes nothing"
    );

    // A bag does not go into itself, and memory says so.
    assert_eq!(
        owner
            .move_from_memory(
                actor,
                command(4),
                LoopMove {
                    item: ItemKey::Instance(id(80)),
                    count: None,
                    target: LoopTarget::Container(ItemKey::Instance(id(90))),
                    slot: None,
                }
            )
            .await,
        Some(LoopMoveResult::Refused(LoopMoveRefusal::NotSupported))
    );
    assert_eq!(harness.count("game_item_loop_move_receipts").await?, 0);

    // The saver of the node, and its planned stop.
    assert_eq!(harness.count("game_character_last_positions").await?, 0);
    let stop = CancellationToken::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    let store = Noted {
        store: DurableChannelStore::new(owner.root, owner.character, owner.holder),
        saves: std::sync::Mutex::default(),
    };
    let (end, saved) = tokio::join!(owner.run_list_with(&store, &stop), async {
        let saved = journal.items_saved(&[session], &[], deadline).await;
        stop.cancel();
        saved
    });
    assert!(saved, "every action is saved");
    assert_eq!(end, RunEnd::Saved);
    assert!(
        !owner.accepts_sessions(),
        "nobody enters a Channel that stops"
    );
    let place = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?
        .position();
    let stored: (i32, i32, i16) = sqlx::query_as(
        "SELECT tile_x, tile_y, tile_floor FROM game_character_last_positions \
          WHERE character_id = encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(
        stored,
        (place.x, place.y, place.floor),
        "the place goes with the items"
    );
    let conditions: Vec<serde_json::Value> =
        sqlx::query_scalar("SELECT snapshot FROM game_character_condition_snapshots")
            .fetch_all(&harness.pool)
            .await?;
    assert_eq!(conditions.len(), 1, "the conditions go with them");
    assert!(
        conditions[0]["conditions"]
            .as_array()
            .is_some_and(|running| !running.is_empty()),
        "the player has eaten"
    );
    assert_eq!(harness.count("game_item_use_records").await?, 2);
    let transactions: i64 =
        sqlx::query_scalar("SELECT count(DISTINCT created_xact_id) FROM game_item_use_records")
            .fetch_one(&harness.pool)
            .await?;
    let saves = store.saves.into_inner().map_err(debug)?;
    let (given, written, took) = *saves.first().ok_or("a save of item actions")?;
    assert_eq!(given, 2, "two stacks of one Character share a save");
    // Only a group whose time is over leaves the second one to the next save.
    assert!(
        written == 2 || (written == 1 && took >= GROUP_TIME),
        "{saves:?}"
    );
    assert_eq!(transactions, if written == 2 { 1 } else { 2 }, "{saves:?}");
    assert_eq!(quantities(harness).await?, [2, 1]);
    assert_eq!(harness.count("game_item_loop_move_receipts").await?, 1);
    let parent: Vec<u8> = sqlx::query_scalar("SELECT decode(replace(parent_item_instance_id::text,'-',''),'hex') FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(id(100).as_slice())
        .fetch_one(&harness.pool)
        .await?;
    assert_eq!(parent, id(70), "the food lies in the main backpack");
    assert_eq!(findings(harness).await?, before);

    // A living session stays connected. One that the list ended is closed, and only once saved.
    assert!(!owner.closed_by_the_list(retained).await);
    let left = owner
        .leave_list(retained.item_fence, Duration::from_secs(2))
        .await
        .ok_or("everything is saved")?;
    left.released();
    assert!(owner.closed_by_the_list(retained).await);
    Ok(())
}
