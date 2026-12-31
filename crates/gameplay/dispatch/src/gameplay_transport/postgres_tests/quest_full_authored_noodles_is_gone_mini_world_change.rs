//! The King's "reward" route. Prepare an active day, an empty backpack, a progression
//! session and adjacent contacts in the palace. The scheduler owns travel and NPC projection.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
use crate::durability::world_event::changes::escort::{CLAIM, COLLAR, RETURN};
use crate::foundation::{ChannelContentPin, CharacterLease, MovementFacing, NpcPlacement};
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::item_view::ItemKey;
use crate::gameplay_transport::npc_talk::NpcTalkBook;
use oteryn_gameplay_world_change::escort::{KING, NOODLES_NPC, ROAMING, SETTLEMENT};
use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTalkIntent};
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent, UseTarget};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::sync::Arc;

#[test]
fn noodles_reward_keyword_and_replay() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = std::time::Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "noodles-reward",
        256 << 20,
        scenario,
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED noodles-reward duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}
fn scenario() -> TestResult {
    run(async |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "noodles_reward", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                world,
                "content-1",
            )?;
        let active = controller.active().ok_or("native generation")?;
        let (x, south, floor) = SETTLEMENT;
        let y = south - 1;
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            pin.qualified_room().map_revision_digest(),
            (x.into(), y.into(), floor.into()),
        );
        let deps = Dependencies::with_content_and_capacity(
            channel_pin,
            crate::content::qualify_native_entry_room(world).map_err(debug)?,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
            4,
        )?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        let epoch = (1..1000)
            .find(|epoch| {
                crate::durability::world_event::changes::roll(world, *epoch, 0)
                    .is_ok_and(|day| day.noodles_anchor.is_some())
            })
            .ok_or("disappearance epoch")?;
        owner.reset_epoch = epoch;
        owner.quest_catalogue = Some(Arc::new(
            oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                .map_err(debug)?
                .catalogue()
                .clone(),
        ));
        let model = NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            npc_catalogue_preproduction_limits(),
        )
        .map_err(debug)?
        .service_model_for_project()
        .map_err(debug)?;
        let book = NpcTalkBook::from_model(&model);
        assert!(book.get(KING).is_some());
        owner.states.chat.install_npc_talk(Arc::new(book));
        let session = deps.admitted.game_session_id;
        owner
            .states
            .chat
            .admit(session, "Nature helper", owner.owner_now());
        owner.states.chat.set_npc_service(session);
        deps.initialize(&owner).await;
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(|()| "gameplay fence")?
            .ok_or("gameplay fence")?;
        let (king, dog) = {
            let mut runtime = deps.runtime.lock().await;
            runtime
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            runtime
                .bind_attacker_lease(
                    deps.actor,
                    session,
                    CharacterLease::new(
                        crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                            .map_err(debug)?,
                        fence.character_lease_generation,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
            runtime
                .install_world_change_cycles(epoch, Default::default())
                .map_err(debug)?;
            let king = runtime
                .place_dynamic_npc(
                    KING,
                    NpcPlacement {
                        x,
                        y: y - 1,
                        floor: -floor,
                        direction: MovementFacing::South,
                    },
                )
                .map_err(debug)?;
            let dog = runtime
                .place_dynamic_npc(
                    NOODLES_NPC,
                    NpcPlacement {
                        x: x + 1,
                        y,
                        floor: -floor,
                        direction: MovementFacing::South,
                    },
                )
                .map_err(debug)?;
            let visible = runtime.visible_entities();
            let entity = |actor| {
                visible
                    .npcs
                    .iter()
                    .find(|npc| npc.actor == actor)
                    .map(|npc| EntityRef {
                        identity: npc.actor.placement_identity(),
                        generation: npc.generation,
                    })
                    .ok_or("visible NPC")
            };
            (entity(king)?, entity(dog)?)
        };
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(active.identity().server_artifact_digest().as_slice()).bind(active.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
        let uuid = sqlx::types::Uuid::from_bytes(*world.as_bytes());
        for epoch in [epoch, epoch + 1] {
            sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES($1,$2::text::numeric,$3,'map-1',$3,$3,$3,'TIBIA_SERVER_SAVE_BERLIN_06',1,to_timestamp(0),'1970-01')")
                .bind(uuid).bind(epoch.to_string()).bind([7u8;32].as_slice()).execute(&h.pool).await?;
        }
        sqlx::query("INSERT INTO game_world_reset_active VALUES($1,$2::text::numeric)")
            .bind(uuid)
            .bind(epoch.to_string())
            .execute(&h.pool)
            .await?;
        let day = h
            .root
            .world_changes(world, epoch)
            .await?
            .ok_or("saved day")?;
        assert!(!day.dog_lady);
        let news = async |expected: bool| -> TestResult {
            let board = h
                .root
                .world_board_announcements(&authority, &h.node, fence.item_fence(), epoch)
                .await
                .map_err(debug)?;
            let cries = h
                .root
                .towncryer_announcements(
                    &authority,
                    &h.node,
                    fence.runtime_scope,
                    fence.scope_ownership_generation,
                    epoch,
                )
                .await?;
            assert_eq!(
                board
                    .iter()
                    .filter(|line| line.starts_with("Not again! Noodles"))
                    .count(),
                usize::from(expected)
            );
            assert_eq!(
                cries
                    .iter()
                    .filter(|line| line.contains("Noodles is gone"))
                    .count(),
                usize::from(expected)
            );
            Ok(())
        };
        news(true).await?;
        news(true).await?;
        let actions = || async {
            sqlx::query_as::<_, (bool, sqlx::types::Uuid)>(
                "SELECT returned, character_id FROM game_world_change_escort_actions
                 WHERE world_id=$1 AND reset_epoch=$2::text::numeric ORDER BY returned",
            )
            .bind(uuid)
            .bind(epoch.to_string())
            .fetch_all(&h.pool)
            .await
        };
        let character = sqlx::types::Uuid::from_bytes(*fence.character_id.as_bytes());
        assert!(actions().await?.is_empty());
        assert!(
            ROAMING
                .get(usize::from(day.noodles_anchor.ok_or("roaming dog")?))
                .is_some()
        );
        super::item_look_fixtures::seed_main_backpack(&h, &[]).await?;
        // A refresh without insertion only updates a session that is already admitted. Admit it
        // as an entry does: the progression binding pays the reward's experience.
        super::qengine_outfit_stories_fixtures::seed_production_progression_context(
            &h, &owner, session,
        )
        .await?;
        let mut admitted = deps.admitted;
        owner.admit_progression_session(&mut admitted).await;
        owner.admit_quest_session(&admitted).await;
        let experience = || async {
            sqlx::query_scalar::<_, i64>(
                "SELECT total_experience FROM game_character_progression_state WHERE character_id=$1",
            ).bind(sqlx::types::Uuid::from_bytes(*fence.character_id.as_bytes()))
            .fetch_one(&h.pool).await
        };
        let callbacks = oteryn_gameplay_quests::quest::reward_callbacks::resolved_callbacks(
            owner.quest_catalogue.as_deref().ok_or("catalogue")?,
        )?;
        let phase_track = callbacks
            .iter()
            .find(|row| row.key == COLLAR)
            .and_then(|row| row.storage.first())
            .ok_or("phase")?
            .track
            .clone();
        let track = &phase_track;
        let pool = &h.pool;
        let phase = |key: &'static str| async move {
            sqlx::query_scalar::<_, i64>(
                "SELECT values_after[array_position(track_keys,$1)] FROM game_character_quest_receipts WHERE transition_key=$2",
            ).bind(track).bind(key).fetch_all(pool).await
        };
        let before_xp = experience().await?;
        let command = |id| UseCommand {
            game_session_id: session,
            command_id: id,
            item_fence: Some(fence.item_fence()),
        };
        let talk = |text: &str| NpcTalkIntent {
            npc_actor: king,
            text: text.into(),
        };
        // King Tibianus answers only to a royal hail, never to "hi".
        let greet = owner
            .npc_talk(deps.actor, command(1), talk("hail king"))
            .await;
        assert_eq!(greet.disposition, NpcIntentDisposition::Ok);
        assert_eq!(
            greet.conversation.ok_or("royal hail")?.lines,
            ["I greet thee, my loyal subject Nature helper."]
        );
        let missing = owner
            .npc_talk(deps.actor, command(2), talk("noodles"))
            .await;
        assert_eq!(
            missing.conversation.ok_or("lost dog")?.lines,
            [
                "The royal dog has disappeared AGAIN! I bet he's taking a walk somewhere outside of Thais. If you want to help bringing him back, I could hand you one of his leashes."
            ]
        );
        assert!(!missing.inventory_changed);
        assert!(phase(COLLAR).await?.is_empty());
        let collar = owner
            .npc_talk(deps.actor, command(3), talk("leashes"))
            .await;
        assert_eq!(collar.disposition, NpcIntentDisposition::Ok);
        assert!(collar.inventory_changed);
        assert_eq!(
            collar.conversation.ok_or("collar reply")?.lines,
            [
                "Well, here's a leash. If you see Noodles, just use it on him to help him find his way home."
            ]
        );
        assert_eq!(phase(COLLAR).await?, [1]);
        let item: sqlx::types::Uuid = sqlx::query_scalar(
            "SELECT item_instance_id FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i14156' AND lifecycle=1",
        ).fetch_one(&h.pool).await?;
        let early = owner.npc_talk(deps.actor, command(4), talk("reward")).await;
        assert!(!early.unknown && !early.inventory_changed);
        assert!(matches!(
            early.disposition,
            NpcIntentDisposition::Ok | NpcIntentDisposition::Rejected
        ));
        assert!(phase(RETURN).await?.is_empty());
        owner.clock_origin -= std::time::Duration::from_secs(1);
        let intent = UseIntent {
            target: UseTarget::Item(std::num::NonZeroU64::new(2).ok_or("handle")?),
            use_with: Some(dog),
            use_with_map_item: None,
            use_with_position: None,
        };
        let use_item = |command, intent| {
            owner.use_event_item(
                deps.actor,
                command,
                intent,
                Some(ItemKey::Instance(*item.as_bytes())),
                true,
            )
        };
        let wrong = use_item(
            command(5),
            UseIntent {
                use_with: Some(king),
                ..intent.clone()
            },
        )
        .await
        .map_err(|_| "wrong target")?
        .ok_or("selected tool")?;
        assert_eq!(wrong.disposition, UseDisposition::Rejected);
        assert!(phase(CLAIM).await?.is_empty());
        let claim = use_item(command(6), intent)
            .await
            .map_err(|_| "escort")?
            .ok_or("selected collar")?;
        assert_eq!(claim.disposition, UseDisposition::Committed);
        assert_eq!(phase(CLAIM).await?, [2]);
        assert_eq!(actions().await?, [(false, character)]);
        news(false).await?;
        assert!(phase(RETURN).await?.is_empty());
        assert_eq!(experience().await?, before_xp);
        let helped = owner
            .npc_talk(deps.actor, command(7), talk("noodles"))
            .await;
        assert_eq!(
            helped.conversation.ok_or("reward prompt")?.lines,
            [
                "You're one of the loyal citizens who helped bring back the royal dog. You absolutely deserve a reward."
            ]
        );
        assert!(!helped.inventory_changed);
        assert!(phase(RETURN).await?.is_empty());
        let returned = owner.npc_talk(deps.actor, command(8), talk("reward")).await;
        assert_eq!(returned.disposition, NpcIntentDisposition::Ok);
        assert!(returned.inventory_changed);
        assert_eq!(
            returned.conversation.ok_or("reward reply")?.lines,
            ["Take some gold from my treasury. Here you are."]
        );
        assert_eq!(phase(RETURN).await?, [3]);
        let replay = owner.npc_talk(deps.actor, command(9), talk("reward")).await;
        assert!(!replay.unknown && !replay.inventory_changed);
        assert!(matches!(
            replay.disposition,
            NpcIntentDisposition::Ok | NpcIntentDisposition::Rejected
        ));
        assert_eq!(phase(RETURN).await?, [3]);
        assert_eq!(actions().await?, [(false, character), (true, character)]);
        news(false).await?;
        let retained: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM game_item_instances WHERE item_instance_id=$1 AND lifecycle=1)",
        ).bind(item).fetch_one(&h.pool).await?;
        assert!(retained);
        let rewarded: i64 = sqlx::query_scalar(
            "SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i3035' AND lifecycle=1",
        ).fetch_one(&h.pool).await?;
        assert_eq!(rewarded, 5);
        assert_eq!(experience().await? - before_xp, 1000);
        let achievement: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/dog_sitter'",
        ).fetch_one(&h.pool).await?;
        assert_eq!(achievement, 1);
        let returned_day = h
            .root
            .world_changes(world, epoch)
            .await?
            .ok_or("return day")?;
        assert!(!returned_day.dog_lady);
        sqlx::query(
            "UPDATE game_world_reset_active SET reset_epoch=$2::text::numeric WHERE world_id=$1",
        )
        .bind(uuid)
        .bind((epoch + 1).to_string())
        .execute(&h.pool)
        .await?;
        assert!(
            h.root
                .world_changes(world, epoch + 1)
                .await?
                .ok_or("next save")?
                .dog_lady
        );
        Ok(())
    })
}
