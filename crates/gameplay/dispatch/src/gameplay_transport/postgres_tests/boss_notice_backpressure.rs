use super::{
    TestResult,
    fixture::{debug, id},
};
use crate::combat::CapturedRewardPrincipal;
use crate::foundation::{
    ChannelContentPin, ChannelRuntimeV1, CharacterId, CharacterLease, GameSessionId,
    MovementLocalPosition, NodeId, RuntimeScopeRefV1, WorldId,
};
use crate::gameplay_transport::{
    kill_reward::{KillSettlementQueue, KillSink, record_creature_kill},
    raid_notices::ServerMessageHub,
};
use oteryn_gameplay_encounter_rules::raid::MAX_ANNOUNCEMENTS;
use oteryn_protocol_oteryn::zones_nologout::ServerMessage;
use std::sync::Arc;

#[test]
fn committed_boss_death_reaches_a_full_notice_queue() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "boss notice scenario panicked")??;
    Ok(())
}

fn scenario() -> TestResult {
    const BOSS: &str = "oteryn:creature.goshnar_s_megalomania_green";
    let world = WorldId::decode(&id(1)).map_err(debug)?;
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../content/spells.manifest.json");
    let native =
        crate::content::native_gameplay::retained_callback_native_fixture_at(world, &manifest);
    let position = MovementLocalPosition {
        x: 33710,
        y: 31634,
        floor: 14,
    };
    let pin = ChannelContentPin::from_activation(
        world,
        1,
        native.source_digest(),
        [2; 32],
        [3; 32],
        [4; 32],
        (position.x, position.y, position.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_scope_assignment(
        RuntimeScopeRefV1::instance(world, id(71)).map_err(debug)?,
        NodeId::decode(&id(3)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        8,
        pin,
    )
    .map_err(debug)?;
    runtime
        .install_companion_policies(native.policies().clone())
        .map_err(debug)?;
    let session = GameSessionId::decode(&id(50)).map_err(debug)?;
    let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
    let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_first_entry_position(actor)
        .map_err(debug)?;
    let character = CharacterId::decode(&id(51)).map_err(debug)?;
    runtime
        .bind_attacker_lease(
            actor,
            session,
            CharacterLease::new(character, 1).map_err(debug)?,
        )
        .map_err(debug)?;

    let health = runtime
        .companion_policy(BOSS)
        .map_err(debug)?
        .maximum_health;
    let boss = runtime
        .admit_pinned_monster_lab_creature(position, BOSS, health)
        .map_err(debug)?;
    runtime.install_creature_policy(boss, BOSS).map_err(debug)?;
    let hit = runtime
        .commit_monster_lab_damage(boss, b"fixture:boss-notice.lethal", health)
        .map_err(debug)?;
    assert!(hit.applied && hit.health_before > 0 && hit.health_after == 0);

    let hub = Arc::new(ServerMessageHub::default());
    let queue = KillSettlementQueue::default();
    queue.bind_kill_notices(&hub);
    assert!(hub.join_selected(session, 1, true, false));
    let status = ServerMessage::StatusText("The soul fire was stomped out in time!".into());
    for _ in 0..MAX_ANNOUNCEMENTS {
        assert!(hub.send_current(session, status.clone()));
    }
    assert!(!hub.send_current(session, status.clone()));
    record_creature_kill(
        &mut runtime,
        KillSink {
            queue: &queue,
            prey: None,
            activity: &[],
            rewards: native.reward_table(),
            charms: None,
        },
        boss,
        CapturedRewardPrincipal {
            actor,
            session,
            character,
            lease_generation: 1,
        },
        200,
        Some(oteryn_simulation_determinism::SemanticTimeMicros::from_micros(200_000)),
    );
    for _ in 0..MAX_ANNOUNCEMENTS {
        assert_eq!(hub.take(session, 1), Some(status.clone()));
    }
    assert_eq!(
        hub.take(session, 1),
        Some(ServerMessage::BossDefeated(BOSS.into()))
    );
    assert_eq!(hub.take(session, 1), None);
    Ok(())
}
use super::{
    TestResult,
    fixture::{debug, id},
};
use crate::combat::CapturedRewardPrincipal;
use crate::foundation::{
    ChannelContentPin, ChannelRuntimeV1, CharacterId, CharacterLease, GameSessionId,
    MovementLocalPosition, NodeId, RuntimeScopeRefV1, WorldId,
};
use crate::gameplay_transport::{
    capabilities::{PRODUCTION_OFFERED_CAPABILITIES, SelectedCapabilities},
    kill_reward::{KillSettlementQueue, KillSink, record_creature_kill},
    raid_notices::ServerMessageHub,
};
use oteryn_gameplay_encounter_rules::raid::MAX_ANNOUNCEMENTS;
use oteryn_protocol_oteryn::zones_nologout::{
    CAPABILITY_BOSS_DEFEATED_V1, CAPABILITY_ZONES_NOLOGOUT_V1, ServerMessage,
};
use std::sync::Arc;

#[test]
fn committed_boss_death_reaches_a_full_notice_queue() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "boss notice scenario panicked")??;
    Ok(())
}

fn scenario() -> TestResult {
    const BOSS: &str = "oteryn:creature.goshnar_s_megalomania_green";
    let world = WorldId::decode(&id(1)).map_err(debug)?;
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../content/spells.manifest.json");
    let native =
        crate::content::native_gameplay::retained_callback_native_fixture_at(world, &manifest);
    let position = MovementLocalPosition {
        x: 33710,
        y: 31634,
        floor: 14,
    };
    let pin = ChannelContentPin::from_activation(
        world,
        1,
        native.source_digest(),
        [2; 32],
        [3; 32],
        [4; 32],
        (position.x, position.y, position.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_scope_assignment(
        RuntimeScopeRefV1::instance(world, id(71)).map_err(debug)?,
        NodeId::decode(&id(3)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        8,
        pin,
    )
    .map_err(debug)?;
    runtime
        .install_companion_policies(native.policies().clone())
        .map_err(debug)?;
    let session = GameSessionId::decode(&id(50)).map_err(debug)?;
    let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
    let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_first_entry_position(actor)
        .map_err(debug)?;
    let character = CharacterId::decode(&id(51)).map_err(debug)?;
    runtime
        .bind_attacker_lease(
            actor,
            session,
            CharacterLease::new(character, 1).map_err(debug)?,
        )
        .map_err(debug)?;

    let health = runtime
        .companion_policy(BOSS)
        .map_err(debug)?
        .maximum_health;
    let boss = runtime
        .admit_pinned_monster_lab_creature(position, BOSS, health)
        .map_err(debug)?;
    runtime.install_creature_policy(boss, BOSS).map_err(debug)?;
    let hit = runtime
        .commit_monster_lab_damage(boss, b"fixture:boss-notice.lethal", health)
        .map_err(debug)?;
    assert!(hit.applied && hit.health_before > 0 && hit.health_after == 0);

    let hub = Arc::new(ServerMessageHub::default());
    let queue = KillSettlementQueue::default();
    queue.bind_kill_notices(&hub);
    let selected = SelectedCapabilities::select(
        PRODUCTION_OFFERED_CAPABILITIES,
        &[CAPABILITY_ZONES_NOLOGOUT_V1, CAPABILITY_BOSS_DEFEATED_V1],
    )
    .ok_or("boss defeat capability selection")?;
    assert!(hub.join_selected(session, 1, &selected));
    let status = ServerMessage::StatusText("The soul fire was stomped out in time!".into());
    for _ in 0..MAX_ANNOUNCEMENTS {
        assert!(hub.send_current(session, status.clone()));
    }
    assert!(!hub.send_current(session, status.clone()));
    record_creature_kill(
        &mut runtime,
        KillSink {
            queue: &queue,
            prey: None,
            activity: &[],
            rewards: native.reward_table(),
            charms: None,
        },
        boss,
        CapturedRewardPrincipal {
            actor,
            session,
            character,
            lease_generation: 1,
        },
        200,
        Some(oteryn_simulation_determinism::SemanticTimeMicros::from_micros(200_000)),
    );
    for _ in 0..MAX_ANNOUNCEMENTS {
        assert_eq!(hub.take(session, 1), Some(status.clone()));
    }
    assert_eq!(
        hub.take(session, 1),
        Some(ServerMessage::BossDefeated(BOSS.into()))
    );
    assert_eq!(hub.take(session, 1), None);
    Ok(())
}
