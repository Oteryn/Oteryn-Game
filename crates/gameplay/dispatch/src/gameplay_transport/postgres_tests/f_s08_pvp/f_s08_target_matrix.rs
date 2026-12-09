use super::appearance_change_postgres_fixtures::observer_visibility_tests as observer;
use super::death_ml_loss_composed_fixtures::production_generation_with_source;
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{ChannelContentPin, CharacterLease, MovementLocalPosition, WorldId};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{AdmittedSession, FreshAdmissionAuthority};
use crate::gameplay_transport::{ComposedFreshAdmission, item_fence_of};
use oteryn_protocol_oteryn::attack::{AttackIntentDisposition, FightModes};
use oteryn_protocol_oteryn::party_skull::encode_party_icons;
use oteryn_protocol_oteryn::pvp_expert::{ExpertFightModes, ExpertMode, encode_expert_fight_modes};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

#[test]
fn f_s08_world_and_mode_rules_gate_live_targets_before_any_harm() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async |admin| {
            for world_type in [1_i16, 2, 3] {
                let h = Harness::create_with_admission_seed(
                    admin.clone(),
                    "s08_target_matrix",
                    false,
                    false,
                )
                .await?;
                let result = target_matrix(&h, world_type).await;
                h.cleanup().await?;
                result?;
            }
            eprintln!(
                "POSTGRES_CASE_COMPLETED f_s08_world_and_mode_rules_gate_live_targets_before_any_harm"
            );
            Ok(())
        })
        .map_err(|error| error.to_string())
    })?
    .join()
    .map_err(|_| "S08 target matrix thread panicked")?
    .map_err(Into::into)
}

async fn target_matrix(h: &Harness, world_type: i16) -> TestResult {
    prepare_current_session(h).await?;
    h.seed_pvp_target().await?;
    observer::admit(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = production_generation_with_source(
        world,
        "content-1",
        Some(include_bytes!(
            "../../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
        )),
    )?;
    let active = controller.active().ok_or("active content")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let room = pin.qualified_room().clone();
    let content = ChannelContentPin::from_activation(
        world,
        1,
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (2, 11, -7),
    );
    let mut deps = Dependencies::with_content(content, room.clone(), native.spell_book().clone())?;
    deps.combat_room = Some(room);
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    let actor = deps.actor;
    let session = deps.admitted.game_session_id;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                actor,
                session,
                CharacterLease::new(
                    crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                    2,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
    }
    deps.initialize(&owner).await;
    let target = observer::initialize(&deps, &owner).await?;
    let target_ref = {
        let mut runtime = deps.runtime.lock().await;
        let before = runtime.read_actor_position(target).map_err(debug)?;
        runtime
            .borrow_movement_position()
            .commit_cardinal(
                before,
                MovementLocalPosition {
                    x: 1,
                    y: 11,
                    floor: -7,
                },
            )
            .map_err(debug)?;
        let player = runtime
            .visible_entities()
            .players
            .into_iter()
            .find(|player| player.actor == target)
            .ok_or("visible player")?;
        EntityRef {
            identity: target.placement_identity(),
            generation: player.generation,
        }
    };

    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1),(encode($2,'hex')::uuid,1)")
        .bind(id(41).as_slice()).bind(id(101).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(pin.identity().server_artifact_digest().as_slice())
        .bind(pin.identity().client_artifact_digest().as_slice())
        .bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,'policy-1')")
        .bind(id(42).as_slice()).execute(&h.pool).await?;
    sqlx::query(
        "INSERT INTO game_spell_field_world_policies
         (world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity)
         VALUES(encode($1,'hex')::uuid,'policy-1',$2,8,60000,
                '99902524e052f37574194466c2949c576e4ab269',session_user,'s08-target-matrix')",
    ).bind(id(42).as_slice()).bind(world_type).execute(&h.pool).await?;

    // Prepare distinct target observations on current Character placements.
    // Tibia manual combat sections 5.3.7 and 5.3.11–5.3.13 and interface section
    // 3.5.2 specify the world gate, secure mode and retaliatory expert modes.
    let cases = [
        (ExpertMode::Dove, false, false, false),
        (ExpertMode::WhiteHand, false, false, false),
        (ExpertMode::YellowHand, false, true, true),
        (ExpertMode::RedFist, true, false, false),
        (ExpertMode::RedFist, false, false, true),
        (ExpertMode::Dove, true, false, true),
    ];
    let mut observation = tokio::time::interval(std::time::Duration::from_millis(100));
    tokio::time::timeout(std::time::Duration::from_secs(15), async {
        loop {
            observation.tick().await;
            let elapsed: bool = sqlx::query_scalar(
                "SELECT r.authorization_decided_at <= floor(extract(epoch FROM clock_timestamp()))::bigint - 10
                   FROM game_durability_fresh_admission_receipts r
                   JOIN game_durability_reconnect_sessions s
                     ON r.replay_key = COALESCE(s.fresh_replay_key, s.initial_fresh_replay_key)
                  WHERE s.game_session_id = encode($1,'hex')::uuid",
            )
            .bind(session.as_bytes().as_slice())
            .fetch_one(&h.pool)
            .await?;
            if elapsed {
                return Ok::<(), sqlx::Error>(());
            }
        }
    }).await??;
    for (index, (mode, secure, marked, allowed_open)) in cases.into_iter().enumerate() {
        let retaliating = index == cases.len() - 1;
        let mut fixture = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role = replica")
            .execute(&mut *fixture)
            .await?;
        sqlx::query(
            "INSERT INTO game_character_pvp_state AS s(character_id, world_id, skull, skull_until)
             VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid,
                     CASE WHEN $3 THEN 1 ELSE 0 END,
                     CASE WHEN $3 THEN clock_timestamp() + interval '30 days' END)
             ON CONFLICT (character_id) DO UPDATE SET skull = EXCLUDED.skull,
             skull_until = EXCLUDED.skull_until, revision = s.revision + 1",
        )
        .bind(id(101).as_slice())
        .bind(id(42).as_slice())
        .bind(marked)
        .execute(&mut *fixture)
        .await?;
        fixture.commit().await?;
        if retaliating {
            sqlx::query(
                "INSERT INTO game_character_pvp_aggression
                 (attacker,target,until_at,scope_generation,attacker_placement,target_placement)
                 VALUES (encode($1,'hex')::uuid,encode($2,'hex')::uuid,clock_timestamp()+interval '60 seconds',1,$3,$4)",
            ).bind(id(101).as_slice()).bind(id(41).as_slice())
                .bind(target.placement_identity().as_slice()).bind(actor.placement_identity().as_slice())
                .execute(&h.pool).await?;
        }
        let command = u64::try_from(index)? * 3 + 1;
        let requested = ExpertFightModes {
            modes: FightModes {
                secure,
                ..FightModes::DEFAULT
            },
            expert: mode,
        };
        assert_eq!(
            owner
                .expert_fight_modes(actor, session, command, requested)
                .await
                .map_err(debug)?,
            AttackIntentDisposition::Ok,
        );
        let expected = match world_type {
            1 => ExpertFightModes {
                expert: ExpertMode::Dove,
                ..requested
            },
            3 => ExpertFightModes {
                modes: FightModes {
                    secure: false,
                    ..requested.modes
                },
                expert: ExpertMode::RedFist,
            },
            _ => requested,
        };
        let observed = owner
            .observe_expert_modes(actor, session)
            .await
            .ok_or("expert mode observation")?;
        assert_eq!(observed, expected);
        if world_type == 1 && mode == ExpertMode::RedFist && !secure {
            let payload = encode_expert_fight_modes(&observed);
            eprintln!("S08_CAPTURE_MODE {payload:02x?}");
        }
        assert_eq!(
            owner.attack_target(actor, session, command + 1, None).await,
            AttackIntentDisposition::Ok,
        );
        let allowed = world_type == 3 || world_type == 2 && allowed_open;
        let outcome = owner
            .attack_target(actor, session, command + 2, Some(target_ref))
            .await;
        assert_eq!(
            outcome,
            if allowed {
                AttackIntentDisposition::Ok
            } else {
                AttackIntentDisposition::Rejected
            },
            "world {world_type}, mode {mode:?}, secure {secure}, marked {marked}, retaliation {retaliating}"
        );
        let state = owner
            .observe_combat_state(actor, session)
            .await
            .ok_or("combat state")?;
        assert_eq!(state.target, allowed.then_some(target_ref));
    }
    let harm: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_pvp_harm")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(harm, 0);
    if world_type == 2 {
        capture_skull_progression(h, &owner, deps.admitted, target_ref).await?;
    }
    Ok(())
}

async fn capture_skull_progression(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    target: EntityRef,
) -> TestResult {
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[6, 42, 134])
            .ok_or("party skull capabilities")?;
    let store = FreshAdmissionStore::from_root(h.root.clone());
    let (current, _) = store.current_session_at(admitted.game_session_id).await?;
    admitted.item_fence = item_fence_of(current);
    for (stored, expected) in [(0_i16, 3), (1, 4), (2, 5)] {
        let mut stage = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role = replica")
            .execute(&mut *stage)
            .await?;
        let staged = sqlx::query(
            "UPDATE game_character_pvp_state
             SET skull = $2, revision = revision + 1,
                 skull_until = CASE WHEN $2 > 0 THEN clock_timestamp() + interval '1 day' END,
                 white_skull_until = clock_timestamp() + interval '15 minutes'
             WHERE character_id = encode($1,'hex')::uuid",
        )
        .bind(id(101).as_slice())
        .bind(stored)
        .execute(&mut *stage)
        .await?;
        assert_eq!(staged.rows_affected(), 1);
        stage.commit().await?;

        let mut icons = owner.observe_party_icons(admitted).await.map_err(debug)?;
        icons.sort_by_key(|icon| icon.entity);
        let shown = icons
            .iter()
            .find(|icon| icon.entity == target)
            .ok_or("target skull")?;
        assert_eq!((shown.shield, shown.skull), (0, expected));
        let payload = encode_party_icons(&icons).map_err(debug)?;
        eprintln!("S08_CAPTURE_SKULL {expected} {target:?} {payload:02x?}");
    }
    Ok(())
}
