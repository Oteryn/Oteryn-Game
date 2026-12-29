//! The source Mayor and the framed damage owner share one durable defence mission.
use super::super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    classic_quests_fixtures::{install_published, talk_expecting},
    fixture::{Harness, debug, id},
    qc_pinned_world,
    quest_world_callbacks_fixtures::wire,
    questpc8_mystery_geometry_fixtures::arrive,
};
use crate::content::{CollisionClass, LogicalCell};
use crate::foundation::{ExactActorRef, MovementLocalPosition};
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::{
    attack::{
        AttackIntentDisposition, COMMAND_TYPE_ATTACK_TARGET_INTENT, encode_attack_intent_result,
        encode_attack_target_intent,
    },
    npc_service::NpcIntentDisposition,
    world_spatial_entities::EntityRef,
};

const MAYOR: &str = "oteryn:npc.mayor_pocaro";
const QUEST: &str = "oteryn:quest.authored.make_believe_quest";
const STORY: &str = "oteryn:quest-progress/make-believe/story";
const THALASSARA: &str = "oteryn:quest-progress/make-believe/thalassara";
const JUGGERNAUT: &str = "oteryn:creature.moonspawn_juggernaut";
pub(super) const MAYOR_APPROACH: TilePos = TilePos {
    x: 34072,
    y: 32504,
    floor: -6,
};
const APPROACH: TilePos = TilePos {
    x: 34094,
    y: 32521,
    floor: -7,
};

pub(super) async fn initialize_combat(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    deps: &super::Dependencies,
    operation: &crate::foundation::fresh_admission_durability::FreshAdmissionOperationV1,
) -> TestResult {
    use crate::foundation::{CharacterId, CharacterLease};
    use crate::gameplay_transport::{
        capabilities::SelectedCapabilities,
        connection::FreshAdmissionAuthority,
        spell_character_facts::{CastFactsLoad, load_character_cast_facts},
    };
    use oteryn_protocol_oteryn::{
        attack::CAPABILITY_ATTACK_V1, npc_service::CAPABILITY_NPC_SERVICE_V1,
        quest_log::CAPABILITY_QUEST_LOG_V1,
        world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    };
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[
            CAPABILITY_WORLD_SPATIAL_ENTITIES,
            CAPABILITY_ATTACK_V1,
            CAPABILITY_NPC_SERVICE_V1,
            CAPABILITY_QUEST_LOG_V1,
        ],
    )
    .ok_or("Salgadora command capabilities")?;
    super::super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    let fence = owner
        .current_quest_fence_durable(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("Salgadora player fence")?;
    let pin = {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .bind_attacker_lease(
                deps.actor,
                fence.game_session_id,
                CharacterLease::new(
                    CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
                    fence.character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        runtime.content_pin().clone()
    };
    admitted.item_fence = Some(fence.item_fence());
    sqlx::query(
        "INSERT INTO game_control_scope_grants
         VALUES (session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)",
    )
    .bind(owner.world_id.as_bytes().as_slice())
    .bind(owner.channel_id.as_bytes().as_slice())
    .execute(&h.pool)
    .await?;
    sqlx::query(
        "SELECT game_content_record_activation(encode($1,'hex')::uuid,
         encode($2,'hex')::uuid,1,NULL,$3,$4,$5)",
    )
    .bind(owner.world_id.as_bytes().as_slice())
    .bind(owner.channel_id.as_bytes().as_slice())
    .bind(pin.server_artifact_digest().as_slice())
    .bind(pin.client_artifact_digest().as_slice())
    .bind(pin.frame_binding_digest().as_slice())
    .execute(&h.pool)
    .await?;
    h.root
        .initialize_admission_equipment(
            owner.character,
            &h.node,
            &fence.item_fence(),
            pin.server_artifact_digest(),
            operation,
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(admitted).await;
    super::super::qengine_outfit_stories_fixtures::earn_level(
        owner,
        admitted,
        owner.character,
        700,
    )
    .await?;
    // The award is durable only, so load the live combat facts after it: at the shared
    // fixture's level 8 no fist swing passes the Juggernaut's armor of 80.
    let facts =
        match load_character_cast_facts(owner.root, owner.character, fence.character_id).await {
            CastFactsLoad::Ready { facts, .. } | CastFactsLoad::NoVocation { facts, .. } => facts,
            CastFactsLoad::Unavailable => return Err("Salgadora combat facts".into()),
        };
    assert_eq!(facts.level, 700);
    {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        states
            .initialize(
                &runtime,
                deps.actor,
                admitted.game_session_id,
                facts,
                (0, 0),
                owner.owner_now(),
            )
            .ok_or("Salgadora combat state")?;
    }
    owner.admit_quest_session(admitted).await;
    Ok(())
}

pub(super) async fn enlist(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
) -> TestResult<EntityRef> {
    let hash = owner
        .quest_catalogue
        .as_ref()
        .and_then(|catalogue| catalogue.definition_hash(QUEST))
        .ok_or("published Make Believe hash")?;
    // Restore the already arrived player's old Venore journey state. Pocaro and
    // native damage must create every subsequent receipt in this case.
    qc_pinned_world::seed_saved_progress(
        h,
        owner,
        admitted,
        QUEST,
        &oteryn_world_bundle::npc::hex(&hash),
        STORY,
        3,
    )
    .await?;
    let (bytes, _) = qc_pinned_world::artifact()?;
    let table = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?.npcs;
    let [mayor] = install_published(owner, admitted, [MAYOR], &table).await?;
    arrive(owner, admitted, MAYOR_APPROACH).await?;
    super::super::classic_quests_fixtures::talk(owner, admitted, mayor, 2300, "hi").await?;
    talk_expecting(
        owner,
        admitted,
        mayor,
        2301,
        "help",
        NpcIntentDisposition::Ok,
    )
    .await?;
    assert_eq!(chapter(h).await?, 1, "Pocaro enlists the arrived player");
    Ok(mayor)
}

pub(super) async fn defend(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    mayor: EntityRef,
    firing: [u8; 16],
) -> TestResult {
    arrive(owner, admitted, APPROACH).await?;
    let player = admitted.runtime_actor.ok_or("Salgadora defence player")?;
    let open = adjacent_open(owner, player).await?;
    let near = MovementLocalPosition {
        x: i32::from(open.x),
        y: i32::from(open.y),
        floor: -i16::from(open.floor),
    };
    let (ordinary, scheduled) = {
        let mut runtime = owner.runtime.lock().await;
        let scheduled = runtime
            .raid_creatures(firing)
            .map_err(debug)?
            .into_iter()
            .filter_map(|row| match row.outcome {
                oteryn_gameplay_entities::carrier::RaidSpawnOutcome::Placed(actor) => Some(actor),
                _ => None,
            })
            .find(|&actor| runtime.matches_live_creature_identity(actor, JUGGERNAUT.as_bytes()))
            .ok_or("scheduled Juggernaut actor")?;
        let pin = runtime.content_pin().clone();
        let ordinary = runtime
            .realize_native_qualification_spawn(pin, JUGGERNAUT, near)
            .map_err(debug)?;
        assert_eq!(
            Some(u64::try_from(ordinary.health)?),
            runtime.live_creature_health(scheduled),
        );
        let ordinary = ordinary.actor;
        assert!(
            runtime
                .live_quest_raid_source(ordinary)
                .map_err(debug)?
                .is_none()
        );
        assert!(
            runtime
                .live_quest_raid_source(scheduled)
                .map_err(debug)?
                .is_some_and(|(_, key)| key == super::salgadora::KEY)
        );
        (ordinary, scheduled)
    };

    hit(owner, admitted, ordinary).await?;
    assert_eq!(
        chapter(h).await?,
        1,
        "an ordinary Juggernaut is no proof of defending Salgadora"
    );
    assert_eq!(receipts(h).await?, 0);
    let destination = adjacent_open(owner, scheduled).await?;
    arrive(owner, admitted, destination).await?;
    hit(owner, admitted, scheduled).await?;
    assert_eq!(
        chapter(h).await?,
        2,
        "damage advances the mission while the Juggernaut is alive"
    );
    assert_eq!(receipts(h).await?, 1);
    hit(owner, admitted, scheduled).await?;
    assert_eq!(receipts(h).await?, 1);
    owner
        .runtime
        .lock()
        .await
        .remove_test_actor(ordinary)
        .map_err(debug)?;

    arrive(owner, admitted, MAYOR_APPROACH).await?;
    super::super::classic_quests_fixtures::talk(owner, admitted, mayor, 2302, "hi").await?;
    talk_expecting(
        owner,
        admitted,
        mayor,
        2303,
        "success",
        NpcIntentDisposition::Ok,
    )
    .await?;
    assert_eq!(
        chapter(h).await?,
        3,
        "Pocaro reveals Recifar only after eligible combat"
    );
    assert_eq!(receipts(h).await?, 1);
    let line = super::super::quest_world_callbacks_fixtures::native_journal_description_and_resume(
        owner,
        admitted,
        "Make Believe",
        "Defend Salgadora",
        true,
    )
    .await?;
    assert!(line.contains("Recifar"), "{line}");
    Ok(())
}

async fn adjacent_open(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    target: ExactActorRef,
) -> TestResult<TilePos> {
    let runtime = owner.runtime.lock().await;
    let at = runtime
        .read_actor_position(target)
        .map_err(debug)?
        .position();
    let occupied = runtime.current_live_creature_census().map_err(debug)?;
    for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
        let cell = LogicalCell {
            x: at.x + dx,
            y: at.y + dy,
            z: i32::from(at.floor),
        };
        let cells = &owner.movement_cells;
        if cells.index().lookup(cells.scope(), cell) == Ok(CollisionClass::Walkable)
            && !occupied.iter().any(|&actor| {
                runtime.read_actor_position(actor).is_ok_and(|position| {
                    let p = position.position();
                    (p.x, p.y) == (cell.x, cell.y)
                })
            })
        {
            return Ok(TilePos {
                x: u16::try_from(cell.x)?,
                y: u16::try_from(cell.y)?,
                floor: -i8::try_from(cell.z)?,
            });
        }
    }
    Err("a current walkable cell next to the Juggernaut".into())
}

async fn hit(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    target: ExactActorRef,
) -> TestResult {
    let player = admitted.runtime_actor.ok_or("Salgadora combat player")?;
    let session = admitted.game_session_id;
    let (entity, health) = {
        let runtime = owner.runtime.lock().await;
        let actor = runtime
            .visible_entities()
            .creatures
            .into_iter()
            .find(|row| row.actor == target)
            .ok_or("visible Juggernaut")?;
        (
            EntityRef {
                identity: target.placement_identity(),
                generation: actor.generation,
            },
            runtime
                .live_creature_health(target)
                .ok_or("live Juggernaut health")?,
        )
    };
    let command = admitted.continuity.next_command_id;
    let response = wire(
        owner,
        admitted,
        command,
        COMMAND_TYPE_ATTACK_TARGET_INTENT,
        encode_attack_target_intent(Some(&entity)).map_err(debug)?,
    )
    .await?;
    assert_eq!(
        response,
        encode_attack_intent_result(AttackIntentDisposition::Ok)
    );
    for _ in 0..64 {
        owner.refresh_attack_weapon(player, session).await;
        owner.drain_auto_attacks().await;
        let current = owner
            .runtime
            .lock()
            .await
            .live_creature_health(target)
            .ok_or("the Juggernaut must survive the hit")?;
        if current < health {
            assert!(current > 0, "the quest must not require a lethal hit");
            return Ok(());
        }
        owner.clock_origin -= std::time::Duration::from_secs(3);
    }
    Err("the framed ordinary attack dealt no positive damage".into())
}

async fn chapter(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce((SELECT value FROM game_character_quest_tracks
         WHERE character_id=encode($1,'hex')::uuid AND track_key=$2),0)",
    )
    .bind(id(41).as_slice())
    .bind(THALASSARA)
    .fetch_one(&h.pool)
    .await?)
}

async fn receipts(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts
         WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2 AND cause_kind='native_hit'",
    )
    .bind(id(41).as_slice())
    .bind(QUEST)
    .fetch_one(&h.pool)
    .await?)
}
