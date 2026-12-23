use super::cyclopedia_fixtures::support::exchange;
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::foundation::{ChannelContentPin, MessageType, decode_wire_envelope};
use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
use crate::gameplay_transport::connection::{
    ConnectionEnd, FirstEntryOutcome, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_protocol_oteryn::skill_display::{
    CAPABILITY_SKILL_DISPLAY_V1, COMMAND_TYPE_SKILL_DISPLAY_QUERY, SkillDisplay,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, encode_client_command,
};
use tokio::io::AsyncWriteExt;

#[test]
fn battle_instinct_skill_display_preserves_fist_on_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(128 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "Battle Instinct skill display worker failed")??;
    Ok(())
}

fn scenario() -> TestResult {
    run(async |admin| {
        reset();
        let h = Harness::create_with_admission_seed(
            admin,
            "battle_instinct_skill_display",
            true,
            false,
        )
        .await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
        let active = controller.active().ok_or("active generation")?;
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            pin.qualified_room().map_revision_digest(),
            (2, 0, 7),
        );
        let deps = Dependencies::with_content_and_capacity(
            channel_pin,
            crate::content::qualify_native_entry_room(world).map_err(debug)?,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
            8,
        )?;
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        deps.initialize(&owner).await;
        let fence = owner
            .current_quest_fence(deps.admitted.game_session_id)
            .await
            .map_err(|_| "current fence")?
            .ok_or("session")?;

        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO game_character_build_state(character_id,vocation,magic_level,mana_spent,fist_level,fist_tries,club_level,club_tries,sword_level,sword_tries,axe_level,axe_tries,distance_level,distance_tries,shielding_level,shielding_tries,fishing_level,fishing_tries,committed_character_revision,last_build_occurrence_id) VALUES(encode($1,'hex')::uuid,'knight',30,0,100,0,100,0,100,0,100,0,100,0,100,0,100,0,2,encode($2,'hex')::uuid) ON CONFLICT(character_id) DO UPDATE SET vocation='knight',magic_level=30,mana_spent=0,fist_level=100,fist_tries=0,club_level=100,club_tries=0,sword_level=100,sword_tries=0,axe_level=100,axe_tries=0,distance_level=100,distance_tries=0,shielding_level=100,shielding_tries=0,fishing_level=100,fishing_tries=0")
            .bind(id(41).as_slice()).bind(id(30).as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(active.identity().server_artifact_digest().as_slice())
            .bind(active.identity().client_artifact_digest().as_slice())
            .bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
        let mut admitted = deps.admitted;
        admitted.item_fence = Some(fence.item_fence());
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            &[OfferedCapability {
                id: CAPABILITY_SKILL_DISPLAY_V1,
                requires: &[],
            }],
            &[CAPABILITY_SKILL_DISPLAY_V1],
        )
        .ok_or("skill display selection")?;
        deps.runtime
            .lock()
            .await
            .bind_attacker_lease(
                deps.actor,
                admitted.game_session_id,
                crate::foundation::CharacterLease::new(
                    crate::foundation::CharacterId::decode(
                        fence.item_fence().character_id.as_bytes(),
                    )
                    .map_err(debug)?,
                    fence.item_fence().character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(id(41).as_slice()).execute(&h.pool).await?;
        let battle = {
            let mut runtime = deps.runtime.lock().await;
            active
                .native_gameplay()
                .ok_or("native gameplay")?
                .install_companion_policies(&mut runtime)
                .map_err(debug)?;
            let at = runtime
                .read_actor_position(deps.actor)
                .map_err(debug)?
                .position();
            let content_pin = runtime.content_pin().clone();
            for (source, (dx, dy)) in [(-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)]
                .into_iter()
                .enumerate()
            {
                runtime
                    .realize_native_qualification_spawn_for_source(
                        u16::try_from(source)?,
                        content_pin.clone(),
                        "oteryn:creature.troll",
                        crate::foundation::MovementLocalPosition {
                            x: at.x + dx,
                            y: at.y + dy,
                            floor: at.floor,
                        },
                    )
                    .map_err(debug)?;
            }
            let mut states = owner.states.spell_states.lock().await;
            let state = states
                .get_mut(&runtime, deps.actor, admitted.game_session_id)
                .ok_or("current player spell state")?;
            *state = crate::spell::cast::PlayerSpellState::new(
                crate::spell::cast::CharacterCastFacts {
                    vocation: crate::spell::Vocation::Knight,
                    level: 500,
                    magic_level: 30,
                    max_health: 150,
                    max_mana: 100,
                    max_soul: 100,
                },
                0,
                0,
            )
            .ok_or("knight spell state")?;
            state
                .load_owned_build(&crate::durability::character_build::DurableBuildState::new(
                    "knight",
                    (30, 0),
                    [(100, 0); 7],
                )?)
                .map_err(debug)?;
            state
                .apply_owner_promotion_transition(true, true, Some(u64::MAX))
                .map_err(debug)?;
            let mut effects =
                oteryn_gameplay_progression::wheel_effects::WheelRuntimeEffects::default();
            effects.active_unique_perks.insert("battle_instinct".into());
            state.install_wheel_effects(effects);
            state
                .wheel_battle_instinct(&runtime, deps.actor, owner.owner_now().get())
                .ok_or("Battle Instinct census")?
        };
        assert!(battle.melee > 0 && battle.shielding > 0);
        // A join's vitals observation re-reads the Wheel and clears effects that have no
        // durable allocation, so read the boosted projection from the owner before any join.
        let bytes = owner
            .skill_display_page(admitted, 1)
            .await
            .ok_or("skill display page")?;
        let display = SkillDisplay::decode(&bytes).ok_or("skill display")?;
        let mut expected = display.loyalty_levels.map(u32::from);
        for value in &mut expected[2..5] {
            *value += battle.melee;
        }
        expected[6] += battle.shielding;
        assert_eq!(display.current_levels, Some(expected));
        // The wire query answers after that join, without the in-memory bonus.
        let (status, bytes) = exchange(
            &owner,
            &mut admitted,
            1,
            COMMAND_TYPE_SKILL_DISPLAY_QUERY,
            &[],
        )
        .await?;
        assert_eq!(status, CommandStatus::Accepted);
        let joined = SkillDisplay::decode(&bytes).ok_or("joined skill display")?;
        assert_eq!(
            joined.current_levels,
            Some(joined.loyalty_levels.map(u32::from))
        );
        // Reinstall the bonus once another join has finished: the wire query reports it too.
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let command_id = admitted.continuity.next_command_id;
        let query = encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id,
                command_type: COMMAND_TYPE_SKILL_DISPLAY_QUERY,
                payload: &[],
            },
        )
        .map_err(debug)?;
        let observed = &owner;
        let driving = async move {
            loop {
                let frame = read_frame(&mut client).await?;
                if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                    == MessageType::SnapshotCommit
                {
                    break;
                }
            }
            {
                let runtime = observed.runtime.lock().await;
                let mut states = observed.states.spell_states.lock().await;
                let state = states
                    .get_mut(&runtime, deps.actor, admitted.game_session_id)
                    .ok_or("current player spell state")?;
                let mut effects =
                    oteryn_gameplay_progression::wheel_effects::WheelRuntimeEffects::default();
                effects.active_unique_perks.insert("battle_instinct".into());
                state.install_wheel_effects(effects);
                let census = state
                    .wheel_battle_instinct(&runtime, deps.actor, observed.owner_now().get())
                    .ok_or("Battle Instinct census")?;
                assert_eq!(
                    (census.melee, census.shielding),
                    (battle.melee, battle.shielding)
                );
            }
            write_frame(&mut client, &query).await?;
            loop {
                let frame = read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() == MessageType::CommandResult {
                    let result = decode_command_result(envelope.payload()).map_err(debug)?;
                    assert_eq!(
                        (result.command_id, result.status),
                        (command_id, CommandStatus::Accepted)
                    );
                    let boosted =
                        SkillDisplay::decode(result.payload).ok_or("boosted skill display")?;
                    assert_eq!(boosted.current_levels, Some(expected));
                    break;
                }
            }
            client.shutdown().await?;
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (end, driven) = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            tokio::join!(
                Box::pin(serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS)),
                driving
            )
        })
        .await?;
        driven?;
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
            "{end:?}"
        );
        eprintln!("BATTLE_INSTINCT_SKILL_DISPLAY POSTGRES_CASE_COMPLETED");
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
