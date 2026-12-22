//! The assembled hall, rematches, and victory use the native World and combat dispatch.
use super::classic_quests_fixtures::travel;
use super::fixture::{Harness, debug};
use super::qengine_outfit_stories_fixtures::seed_quest_prerequisites;
use super::quest_world_callbacks_fixtures::local;
use super::questpc8_authored_programmes_fixtures::step;
use super::shards_research_fixtures::enable_native_views;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::foundation::{CommandId, CommandRef, ExactActorRef, OwnerDamageCommand};
use oteryn_gameplay_quests::quest::make_believe::{QUEST, THALASSARA};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::StepDirection;
use std::time::Duration;

pub(super) const NAME: &str = "make-believe-phosphorus-journey";
pub(super) const DIFFICULTY_NAME: &str = "make-believe-phosphorus-selected-level";
pub(super) const START: Position = at(33679, 32750);
const LEVER: Position = at(33679, 32749);
const HALL: Position = at(33743, 32753);
const PEER_STAND: Position = at(33678, 32751);
const PEER_LANDING: Position = at(33744, 32753);
const FIRST: &str = "oteryn:creature.phosphorus";
const ROLES: [(&str, Position); 5] = [
    ("oteryn:creature.knight_rival", at(33752, 32756)),
    ("oteryn:creature.paladin_rival", at(33742, 32759)),
    ("oteryn:creature.sorcerer_rival", at(33752, 32748)),
    ("oteryn:creature.druid_rival", at(33732, 32748)),
    ("oteryn:creature.monk_rival", at(33732, 32756)),
];
const ROUNDS: [(Position, StepDirection, Position, &str); 3] = [
    (
        at(33748, 32745),
        StepDirection::East,
        at(33807, 32754),
        "oteryn:creature.maior_domus_final",
    ),
    (
        at(33817, 32757),
        StepDirection::North,
        at(33865, 32752),
        "oteryn:creature.mimar_haffar_final",
    ),
    (
        at(33878, 32752),
        StepDirection::East,
        at(33743, 32754),
        "oteryn:creature.phosphorus_final",
    ),
];
const EXIT_APPROACH: Position = at(33748, 32746);
const EXIT_LANDING: Position = at(33679, 32752);
const CASTLE: Position = Position {
    x: 33988,
    y: 32640,
    floor: -6,
};
const CASTLE_RETURN: Position = at(33679, 32753);
const FORGE_APPROACH: Position = Position {
    x: 33988,
    y: 32641,
    floor: -6,
};
const WAYLAND: Position = Position {
    x: 33955,
    y: 32642,
    floor: -6,
};
const FORGE: Position = Position {
    x: 33954,
    y: 32642,
    floor: -6,
};
const FORGE_SHORTCUTS: [(u16, Position); 3] = [
    (32641, EXIT_LANDING),
    (32642, at(33681, 32685)),
    (32643, at(33805, 32685)),
];

const fn at(x: u16, y: u16) -> Position {
    Position { x, y, floor: -15 }
}

pub(super) fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    super::qc_pinned_world::crop(
        native,
        START,
        &[
            HALL,
            ROUNDS[0].2,
            ROUNDS[1].2,
            ROUNDS[2].2,
            EXIT_APPROACH,
            CASTLE,
            FORGE,
            at(33681, 32685),
            at(33805, 32685),
            at(33879, 32752),
        ],
    )
}

async fn subject(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    key: &str,
) -> TestResult<ExactActorRef> {
    let runtime = owner.runtime.lock().await;
    let mut found = runtime
        .positioned_melee_census()
        .map_err(debug)?
        .into_iter()
        .filter(|(actor, _, _)| runtime.matches_live_creature_identity(*actor, key.as_bytes()));
    let (actor, _, _) = found.next().ok_or_else(|| format!("admitted {key}"))?;
    assert!(found.next().is_none(), "one exact actor for {key}");
    Ok(actor)
}

async fn move_creature(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    at: Position,
) -> TestResult {
    let mut runtime = owner.runtime.lock().await;
    let snapshot = runtime.read_actor_position(actor).map_err(debug)?;
    runtime
        .borrow_movement_position()
        .commit_creature_relocation(actor, snapshot, local(at))
        .map_err(debug)?;
    Ok(())
}

async fn advance(owner: &mut ComposedFreshAdmission<'_, '_, '_>, time: Duration) -> TestResult {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(time)
        .ok_or("Phosphorus fight clock")?;
    owner.drain_quest_encounter_deadlines().await;
    Ok(())
}

async fn hit_phosphorus(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    boss: ExactActorRef,
    command: u64,
) -> TestResult<(i64, i64)> {
    let player = admitted.runtime_actor.ok_or("Phosphorus adventurer")?;
    let mut runtime = owner.runtime.lock().await;
    let damage = runtime.live_creature_health(boss).ok_or("live shielded Phosphorus")?;
    let result = runtime
        .borrow_exact_actor_commit_at(owner.owner_now().get() / 1_000)
        .commit_swing_damage_for_bound_attacker(
            boss,
            player,
            CommandRef::new(
                admitted.game_session_id,
                CommandId::new(command).map_err(debug)?,
            ),
            1,
            OwnerDamageCommand {
                target: FIRST.as_bytes(),
                occurrence: admitted.game_session_id.as_bytes(),
                binding: b"phosphorus-protection",
                damage: i64::try_from(damage)?,
            },
        )
        .map_err(debug)?;
    assert!(result.applied);
    Ok((result.health_before, result.health_after))
}

pub(super) async fn exercise_selected(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    use oteryn_protocol_oteryn::boss_difficulty::{self as wire, Reply, Request};
    use super::boss_difficulty_fixtures::exchange;

    super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    enable_native_views(owner, admitted)?;
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, admitted).await?;
    use crate::gameplay_transport::{capabilities::SelectedCapabilities, connection::FreshAdmissionAuthority};
    let mut capabilities = admitted.continuity.selected_capabilities.as_slice().to_vec();
    capabilities.extend([
        oteryn_protocol_oteryn::boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1,
        wire::CAPABILITY_BOSS_DIFFICULTY_V1,
    ]);
    capabilities.sort_unstable();
    capabilities.dedup();
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &capabilities)
            .ok_or("native Phosphorus difficulty capability")?;
    let pin = owner.quest_catalogue.as_ref().and_then(|cat| cat.definition_hash(QUEST))
        .ok_or("Make Believe pin")?;
    seed_quest_prerequisites(h, owner, admitted, &[(THALASSARA.into(), 10)], 176).await?;
    super::qc_pinned_world::seed_unfinished_state(h, QUEST, &oteryn_world_bundle::npc::hex(&pin)).await?;
    owner.refresh_quest_session(admitted.game_session_id, true).await;
    travel(owner, admitted, START).await?;

    let character = admitted.item_fence.ok_or("Phosphorus Character fence")?.character_id;
    let key = crate::durability::quest_world_callback::phosphorus_world::KEY;
    sqlx::query("INSERT INTO game_character_boss_difficulty_records(character_id,boss_key,highest_defeated)
        VALUES(encode($1,'hex')::uuid,$2,14)")
        .bind(character.as_bytes().as_slice()).bind(key).execute(&h.pool).await?;
    let command = admitted.continuity.next_command_id;
    let request = wire::encode_request(&Request::OpenWithProgress { boss_key: key.into() })
        .map_err(debug)?;
    let (status, payload) = exchange(owner, admitted, command, &request).await?;
    assert_eq!(status, crate::foundation::CommandStatus::Accepted);
    let Reply::Window { context, personal_highest: 14, unlocked_max: 15, .. } =
        wire::decode_reply(&payload).map_err(debug)?
    else { return Err("published native Phosphorus progress window".into()); };
    let command = admitted.continuity.next_command_id;
    let request = wire::encode_request(&Request::Start { context, difficulty: 15 }).map_err(debug)?;
    let (status, payload) = exchange(owner, admitted, command, &request).await?;
    assert_eq!(status, crate::foundation::CommandStatus::Accepted);
    assert_eq!(wire::decode_reply(&payload).map_err(debug)?, Reply::Closed { context });
    let attempt: (i16, i64) = sqlx::query_as("SELECT a.difficulty,count(p.character_id)
        FROM game_phosphorus_world_attempts a JOIN game_phosphorus_world_attempt_participants p USING(difficulty_context_id)
        WHERE a.difficulty_context_id=encode($1,'hex')::uuid GROUP BY a.difficulty")
        .bind(context.as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(attempt, (15, 1));

    advance(owner, Duration::from_secs(1)).await?;
    let boss = subject(owner, FIRST).await?;
    let expected = {
        let runtime = owner.runtime.lock().await;
        runtime.companion_policy(FIRST).map_err(debug)?.maximum_health * 175 / 100
    };
    assert_eq!(
        owner.runtime.lock().await.live_creature_health(boss),
        Some(u64::try_from(expected)?)
    );
    let augur = subject(owner, "oteryn:creature.moonsilver_augur").await?;
    assert!(owner.runtime.lock().await.live_creature_health(augur).is_some());
    let (before, after) = hit_phosphorus(owner, admitted, boss, 9920).await?;
    assert_eq!(before, expected);
    assert_eq!(after, before);
    finish_trial(owner, admitted, h, boss, None).await?;
    let outcome: (i16, bool, bool) = sqlx::query_as(
        "SELECT record.highest_defeated, attempt.death_id IS NOT NULL,
            EXISTS(SELECT 1 FROM game_boss_reward_deaths d WHERE d.death_id=attempt.death_id
                AND d.boss_key='oteryn:creature.phosphorus_final')
         FROM game_phosphorus_world_attempts attempt
         JOIN game_character_boss_difficulty_records record ON record.character_id=encode($2,'hex')::uuid
         WHERE attempt.difficulty_context_id=encode($1,'hex')::uuid AND record.boss_key=$3",
    )
    .bind(context.as_slice())
    .bind(character.as_bytes().as_slice())
    .bind(key)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(outcome, (15, true, true));

    Ok(())
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    enable_native_views(owner, admitted)?;
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, admitted).await?;
    let _source = super::house_transfer_fixtures::RecoverySource::start(h).await?;
    let mut peer = super::maior_native_fixtures::peer(owner, h, admitted).await?;
    owner.admit_premium(super::fixture::id(63), peer.game_session_id);
    let pin = owner
        .quest_catalogue
        .as_ref()
        .and_then(|cat| cat.definition_hash(QUEST))
        .ok_or("Make Believe pin")?;
    seed_quest_prerequisites(h, owner, admitted, &[(THALASSARA.into(), 10)], 176).await?;
    super::qc_pinned_world::seed_unfinished_state(h, QUEST, &oteryn_world_bundle::npc::hex(&pin))
        .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let peer_character = peer.item_fence.ok_or("Phosphorus peer fence")?.character_id;
    seed_quest_prerequisites(h, owner, &peer, &[(THALASSARA.into(), 9)], 177).await?;
    super::qc_pinned_world::seed_unfinished_state_for(
        h,
        *peer_character.as_bytes(),
        QUEST,
        &oteryn_world_bundle::npc::hex(&pin),
    )
    .await?;
    owner.refresh_quest_session(peer.game_session_id, true).await;
    travel(owner, &peer, PEER_STAND).await?;
    assert_eq!(
        super::lovers_fixtures::use_source(owner, admitted, LEVER, 2).await?,
        UseDisposition::Rejected,
        "a party member must complete the Guardian Trial before admission"
    );
    seed_quest_prerequisites(h, owner, &peer, &[(THALASSARA.into(), 10)], 178).await?;
    owner.refresh_quest_session(peer.game_session_id, true).await;
    let peer_actor = peer.runtime_actor.ok_or("Phosphorus peer actor")?;
    assert!(owner.refresh_source_party_presence(peer_actor, peer.game_session_id).await);
    assert_eq!(
        super::lovers_fixtures::use_source(owner, admitted, LEVER, 2).await?,
        UseDisposition::Committed
    );
    assert_eq!(
        owner.runtime.lock().await.read_actor_position(peer_actor).map_err(debug)?.position(),
        local(PEER_LANDING),
    );
    advance(owner, Duration::from_secs(1)).await?;
    let boss = subject(owner, FIRST).await?;
    let (start, shielded) = hit_phosphorus(owner, admitted, boss, 9920).await?;
    assert_eq!(start, shielded);
    cross_a_draining_rift(owner, admitted).await?;
    clear_the_active_curse(owner, admitted).await?;
    finish_trial(owner, admitted, h, boss, Some((&mut peer, peer_character))).await?;
    complete_at_fate_forge(owner, admitted, h).await
}

async fn finish_trial(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    boss: ExactActorRef,
    mut teammate: Option<(&mut AdmittedSession, crate::domain::CharacterId)>,
) -> TestResult {
    let first = subject(owner, ROLES[0].0).await?;
    super::questpc7_native_deaths_fixtures::lethal_creature_with_quest_reactions(
        owner, admitted, first, 9921, ROLES[0].0,
    )
    .await?;
    advance(owner, Duration::from_secs(1)).await?;
    assert_ne!(subject(owner, ROLES[0].0).await?, first);
    for (index, (role, floor)) in ROLES.into_iter().enumerate() {
        let rival = subject(owner, role).await?;
        move_creature(owner, boss, HALL).await?;
        move_creature(owner, rival, floor).await?;
        super::questpc7_native_deaths_fixtures::lethal_creature_with_quest_reactions(
            owner,
            admitted,
            rival,
            9930 + u64::try_from(index)?,
            role,
        )
        .await?;
        advance(owner, Duration::from_secs(1)).await?;
    }
    assert_eq!(hit_phosphorus(owner, admitted, boss, 9940).await?.1, 1);
    advance(owner, Duration::from_secs(1)).await?;
    assert!(!owner.runtime.lock().await.contains_live_creature(boss));
    for (index, (approach, direction, arrival, key)) in ROUNDS.into_iter().enumerate() {
        travel(owner, admitted, approach).await?;
        let command = admitted.continuity.next_command_id;
        step(owner, admitted, command, direction).await?;
        let player = admitted.runtime_actor.ok_or("Phosphorus party member")?;
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .read_actor_position(player)
                .map_err(debug)?
                .position(),
            local(arrival)
        );
        advance(owner, Duration::from_secs(1)).await?;
        if index == 0 && let Some((peer, peer_character)) = &mut teammate {
            let (first_approach, direction, first_arrival, _) = ROUNDS[0];
            travel(owner, admitted, at(first_arrival.x, first_arrival.y + 1)).await?;
            step_to(owner, peer, first_approach, direction, first_arrival).await?;
            let value = character_stage(h, peer_character.as_bytes()).await?;
            assert_eq!(value, 12, "only the lever user previously held stage eleven");
        }
        let rematch = subject(owner, key).await?;
        if index == 0 {
            if teammate.is_some() {
                walk_into_a_rooting_cloud(owner, admitted).await?;
            } else {
                advance(owner, Duration::from_secs(8)).await?;
                assert_root_blocks_step(owner, admitted, StepDirection::East).await?;
                advance(owner, Duration::from_secs(3)).await?;
            }
        }
        super::questpc7_native_deaths_fixtures::lethal_creature_with_quest_reactions(
            owner,
            admitted,
            rematch,
            9950 + u64::try_from(index)?,
            key,
        )
        .await?;
        advance(owner, Duration::from_secs(1)).await?;
    }
    travel(owner, admitted, EXIT_APPROACH).await?;
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, StepDirection::East).await?;
    let player = admitted.runtime_actor.ok_or("victorious adventurer")?;
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(player)
            .map_err(debug)?
            .position(),
        local(EXIT_LANDING)
    );
    let character = admitted.item_fence.ok_or("Phosphorus victor fence")?.character_id;
    let value = character_stage(h, character.as_bytes()).await?;
    assert_eq!(value, 15);
    Ok(())
}

async fn character_stage(h: &Harness, character: &[u8]) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT value FROM game_character_quest_tracks
         WHERE track_key=$1 AND character_id=encode($2,'hex')::uuid",
    )
    .bind(THALASSARA)
    .bind(character)
    .fetch_one(&h.pool)
    .await?)
}

async fn step_to(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    from: Position,
    direction: StepDirection,
    expected: Position,
) -> TestResult {
    travel(owner, admitted, from).await?;
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, direction).await?;
    let player = admitted.runtime_actor.ok_or("Phosphorus adventurer")?;
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(player)
            .map_err(debug)?
            .position(),
        local(expected),
    );
    Ok(())
}

async fn complete_at_fate_forge(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    const WAYLAND_KEY: &str = "oteryn:npc.wayland_smythers";
    const BOW_INPUTS: [u32; 4] = [54480, 34088, 43877, 53225];
    const BOW: u32 = 53226;
    use super::shards_research_fixtures::{quantity, speak_quest_wire};

    step_to(owner, admitted, CASTLE_RETURN, StepDirection::South, CASTLE).await?;
    step_to(owner, admitted, FORGE_APPROACH, StepDirection::West, FORGE).await?;

    let (bytes, _) = super::qc_pinned_world::artifact()?;
    let mut table = oteryn_world_bundle::bundle::read(&bytes)?.npcs;
    table.npcs.retain(|row| row.key == WAYLAND_KEY);
    for row in &mut table.npcs {
        row.placements
            .retain(|p| (p.x, p.y, p.floor) == (WAYLAND.x, WAYLAND.y, WAYLAND.floor));
    }
    assert_eq!(table.npcs[0].placements.len(), 1);
    let [wayland] =
        super::classic_quests_fixtures::install_published(owner, admitted, [WAYLAND_KEY], &table)
            .await?;
    super::nihaka_fixtures::carried_prerequisites(owner, admitted, FORGE, &BOW_INPUTS).await?;
    for input in BOW_INPUTS {
        assert_eq!(quantity(h, owner, input).await?, 1);
    }
    assert_eq!(quantity(h, owner, BOW).await?, 0);
    speak_quest_wire(owner, admitted, wayland, &["hi", "forge bow"]).await?;
    let character = admitted.item_fence.ok_or("Fate Forge character fence")?.character_id;
    let finished: bool = sqlx::query_scalar(
        "SELECT completed_character_revision IS NOT NULL
         FROM game_character_quest_states
         WHERE quest_key=$1 AND character_id=encode($2,'hex')::uuid",
    )
    .bind(QUEST)
    .bind(character.as_bytes().as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert!(finished);
    assert_eq!(quantity(h, owner, BOW).await?, 1);
    for input in BOW_INPUTS {
        assert_eq!(quantity(h, owner, input).await?, 0);
    }

    for (y, destination) in FORGE_SHORTCUTS {
        let approach = Position {
            x: 33961,
            y,
            floor: -6,
        };
        step_to(owner, admitted, approach, StepDirection::West, destination).await?;
    }
    Ok(())
}

async fn cross_a_draining_rift(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    use crate::map::view::MapFacts;
    const RIFT: u16 = 53682;
    const APPROACHES: [(i32, i32, StepDirection); 4] = [
        (0, 1, StepDirection::North),
        (1, 0, StepDirection::West),
        (0, -1, StepDirection::South),
        (-1, 0, StepDirection::East),
    ];
    let player = admitted.runtime_actor.ok_or("Rift adventurer")?;
    let session = admitted.game_session_id;
    advance(owner, Duration::from_secs(8)).await?;
    let rift = {
        let map = owner.bundle_map().ok_or("Phosphorus World")?;
        let tile = |x, y| crate::map::overlay::TilePos { x, y, floor: -15 };
        let found: Vec<_> = (HALL.x - 2..=HALL.x + 2)
            .flat_map(|x| (HALL.y - 2..=HALL.y + 2).map(move |y| tile(x, y)))
            .filter(|at| {
                map.facts
                    .movement_items(*at)
                    .iter()
                    .any(|item| item.facts.appearance_id == RIFT)
            })
            .collect();
        assert_eq!(found.len(), 1, "one native rift in the active hall");
        found[0]
    };
    let map = owner.bundle_map().ok_or("Phosphorus World")?;
    let (from, direction) = APPROACHES
        .into_iter()
        .find_map(|(dx, dy, direction)| {
            let x = u16::try_from(i32::from(rift.x) + dx).ok()?;
            let y = u16::try_from(i32::from(rift.y) + dy).ok()?;
            let cell = crate::map::overlay::TilePos { x, y, floor: -15 };
            (map.overlay.base().tile(x, y, -15).is_some()
                && !map
                    .facts
                    .quest_callback_blocked(map.overlay.base(), cell, false))
            .then_some((at(x, y), direction))
        })
        .ok_or("walkable rift approach")?;
    let (_, before) = owner
        .observe_actor_vitals(player, session)
        .await
        .ok_or("pre-rift vitals")?;
    assert!(before.health > 0);
    step_to(owner, admitted, from, direction, at(rift.x, rift.y)).await?;
    let (_, after) = owner
        .observe_actor_vitals(player, session)
        .await
        .ok_or("post-rift vitals")?;
    assert_eq!(
        after.health,
        before.health - u32::try_from(u64::from(before.health) * 2 / 5)?
    );
    let map = owner.bundle_map().ok_or("Phosphorus World")?;
    assert!(
        !map.facts
            .movement_items(rift)
            .iter()
            .any(|item| item.facts.appearance_id == RIFT)
    );
    Ok(())
}

async fn clear_the_active_curse(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    use super::phosphorus_field_fixtures::is_cursed;
    use super::quest_world_callbacks_fixtures::wire;
    use crate::map::view::MapFacts;
    use oteryn_protocol_oteryn::world_spatial::{
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDisposition, decode_step_result,
        encode_step_intent,
    };
    const NEIGHBOURS: [(i32, i32, StepDirection); 4] = [
        (1, 0, StepDirection::East),
        (0, 1, StepDirection::South),
        (-1, 0, StepDirection::West),
        (0, -1, StepDirection::North),
    ];
    advance(owner, Duration::from_secs(4)).await?;
    assert!(is_cursed(owner, admitted).await?);
    let player = admitted
        .runtime_actor
        .ok_or("cursed Phosphorus adventurer")?;
    let current = owner
        .runtime
        .lock()
        .await
        .read_actor_position(player)
        .map_err(debug)?
        .position();
    let map = owner.bundle_map().ok_or("Phosphorus World")?;
    let direction = NEIGHBOURS
        .into_iter()
        .find_map(|(dx, dy, direction)| {
            let tile = crate::map::overlay::TilePos {
                x: u16::try_from(current.x + dx).ok()?,
                y: u16::try_from(current.y + dy).ok()?,
                floor: -15,
            };
            map.facts
                .movement_items(tile)
                .iter()
                .any(|item| item.facts.appearance_id == 54636)
                .then_some(direction)
        })
        .ok_or("reachable Shimmering Field")?;
    let command = admitted.continuity.next_command_id;
    let reply = wire(
        owner,
        admitted,
        command,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        encode_step_intent(direction),
    )
    .await?;
    assert_eq!(
        decode_step_result(&reply).map_err(debug)?,
        StepDisposition::Moved
    );
    assert!(!is_cursed(owner, admitted).await?);
    Ok(())
}

async fn walk_into_a_rooting_cloud(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    let cursor = owner
        .bundle_map()
        .ok_or("Phosphorus World")?
        .facts
        .movement_effects_since(0)
        .last()
        .map_or(0, |(sequence, _, _)| *sequence);
    advance(owner, Duration::from_secs(8)).await?;
    let map = owner.bundle_map().ok_or("Phosphorus World")?;
    let effects = map.facts.movement_effects_since(cursor);
    assert!(effects.iter().any(|(_, _, effect)| *effect == 38));
    let cloud = effects
        .into_iter()
        .find_map(|(_, at, effect)| (effect == 55).then_some(at))
        .ok_or("the active rematch rooting cloud")?;
    let directions = [
        (1, 0, StepDirection::East, StepDirection::West),
        (0, 1, StepDirection::South, StepDirection::North),
        (-1, 0, StepDirection::West, StepDirection::East),
        (0, -1, StepDirection::North, StepDirection::South),
    ];
    let (approach, enter, leave) = directions
        .into_iter()
        .find_map(|(dx, dy, enter, leave)| {
            let x = u16::try_from(i32::from(cloud.x) - dx).ok()?;
            let y = u16::try_from(i32::from(cloud.y) - dy).ok()?;
            let tile = crate::map::overlay::TilePos { x, y, floor: -15 };
            (map.overlay.base().tile(x, y, -15).is_some()
                && !map
                    .facts
                    .quest_callback_blocked(map.overlay.base(), tile, false))
            .then_some((at(x, y), enter, leave))
        })
        .ok_or("walkable rooting cloud approach")?;
    step_to(owner, admitted, approach, enter, at(cloud.x, cloud.y)).await?;
    assert_root_blocks_step(owner, admitted, leave).await?;
    advance(owner, Duration::from_secs(3)).await?;
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, leave).await?;
    Ok(())
}


async fn assert_root_blocks_step(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    direction: StepDirection,
) -> TestResult {
    use super::quest_world_callbacks_fixtures::wire;
    use oteryn_gameplay_domain::domain::condition::StatusKind;
    use oteryn_protocol_oteryn::world_spatial::{
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDisposition, decode_step_result,
        encode_step_intent,
    };
    let actor = admitted.runtime_actor.ok_or("rooted Phosphorus adventurer")?;
    {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let player = states.get(&runtime, actor, admitted.game_session_id)
            .ok_or("rooted player's native condition owner")?;
        assert!(player.owned_conditions().has_status(StatusKind::Rooted, owner.owner_now().get()));
    }
    let command = admitted.continuity.next_command_id;
    let reply = wire(
        owner,
        admitted,
        command,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        encode_step_intent(direction),
    )
    .await?;
    assert_eq!(
        decode_step_result(&reply).map_err(debug)?,
        StepDisposition::Blocked
    );
    Ok(())
}
