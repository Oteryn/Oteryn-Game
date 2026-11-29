//! P14: offline statue/book training, exercised through the native player protocol.
//!
//! Player scenario derived from the P14 matrix/audit row and the dispatch owner:
//! 1. Log in and verify that the server offered training capability 54.
//! 2. Send OFFLINE_TRAINING with a nonexistent handle; expect a rejected command frame carrying
//!    the explicit refused training result and no logout or offline-training state delta.
//! 3. Walk through the compiled world to an authored offline-training statue, obtain its live
//!    server-issued handle, and send OFFLINE_TRAINING; expect disposition 3, a nonzero durable
//!    character revision and pool, followed by the server ending the session.
//! 4. Make a fresh admission after that logout and query General Stats; expect a new game session
//!    and the durable offline-training pool (with the first ten minutes excluded from accrual) to
//!    remain present.
//! 5. Find and use the donor training book (11441); require its instructional dialog.
use super::client_row_p14::{
    STATUE, STATUE_KEY, durable_training_state, map_statue_handle, verify_statue_placement,
};
use super::harness_support::{self, CapacityAssertions};
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity;
use oteryn_protocol_oteryn::item_view::ItemHandle;
use oteryn_protocol_oteryn::loop_training::{
    CAPABILITY_TRAINING_V1, COMMAND_TYPE_OFFLINE_TRAINING, TrainingResult,
};
use oteryn_protocol_oteryn::world_map::{
    MapDefinition, MapOrigin, WorldMapViewDelta, WorldMapViewSnapshot,
};
use std::num::{NonZeroU32, NonZeroU64};

const BOOK: &str = "oteryn:item.tibia.i11441";
const BOOK_POSITION: TilePos = TilePos {
    x: 32352,
    y: 32234,
    floor: -7,
};
// Global Tibia, Offline Training (Book).
const BOOK_TEXT_SHA256: [u8; 32] = [
    0x38, 0x87, 0xe5, 0x73, 0x64, 0x6b, 0xad, 0x1b, 0xa7, 0x92, 0xd2, 0x04, 0x18, 0x93, 0x29, 0x61,
    0x34, 0x8c, 0x10, 0x62, 0xd7, 0x55, 0x30, 0x54, 0xa6, 0xe3, 0x88, 0x19, 0x20, 0xb1, 0x6a, 0x1a,
];
// Tibia Get Help 178 specifies a 12-hour cap.
pub(super) const MAX_TRAINING_POOL_SECONDS: u32 = 12 * 60 * 60;
const EARNED_TRAINING_WAIT: Duration = Duration::from_secs(661);

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result = verdict::indexed_timeout(
        EARNED_TRAINING_WAIT + Duration::from_secs(240),
        verdict::observe(journey(clients)),
    )
    .await;
    let result = match result {
        Ok(result) => result,
        Err(_) => {
            Err("step=journey observed=timeout-with-offline-training-wait need=reachable-statue-and-replies".into())
        }
    };
    if let Err(error) = &result {
        evidence(&format!("P14_GAP {error}"));
    }
    evidence(&format!(
        "e2e_all scenario=P14.full status={} seconds={:.3}",
        if result.is_ok() { "PASS" } else { "FAIL" },
        started.elapsed().as_secs_f64()
    ));
}

fn matches_short_offline_pool(seconds: u32, fresh_minutes: u16) -> bool {
    fresh_minutes != 0 && u32::from(fresh_minutes) == seconds / 60
}

fn verify_initial_pool(durable_seconds: i32, displayed_minutes: u16) -> TestResult {
    let expected = MAX_TRAINING_POOL_SECONDS;
    if u32::try_from(durable_seconds)? != expected
        || !matches_short_offline_pool(expected, displayed_minutes)
    {
        return Err(format!(
            "P14 initial training pool expected {expected}s, observed {durable_seconds}s durable and {displayed_minutes}min displayed"
        ).into());
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes.clone(),
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let index = provisioning::item_index()?;
    let reference = index
        .definition_ref("Item", STATUE_KEY, "definition-r1")
        .ok_or("pinned statue definition missing")?;
    verify_statue_placement(&bytes, reference)?;
    let dedicated = character_prep::dedicated_character(clients, "NODE_BOOT_Q_P14_ACCOUNT").await?;
    let scope = dedicated.clients(clients);
    let mut client = connect_character(&scope, 0xb4, 0).await?;
    let mut collateral = TrainingCollateral::new(&client)?;
    collateral.require_baseline(&mut client).await?;
    prepare_premium(&mut client, "P14.full").await?;
    let offered = client
        .selected_capabilities()
        .contains(&CAPABILITY_TRAINING_V1);

    let before_session = client.join_snapshot().game_session_id;
    let before_stats = general_stats_payload(&mut client).await?;
    let before_pool = displayed_pool(&before_stats)?;
    let character = &scope.characters[0];
    let before_training = durable_training_state(clients.url, character).await?;
    require_unarmed_training(before_training.1)?;
    verify_initial_pool(before_training.0, before_pool)?;
    let before_position = client.world_spatial().actor_position;
    let inventory = client
        .session_mut()
        .inventory()
        .cloned()
        .ok_or("missing initial inventory")?;
    collateral.begin(&mut client)?;
    let before_refusal = durable_build_snapshot(clients.url, character).await?;
    let expected_levels = durable_skill_levels(&before_refusal)?;
    verify_displayed_skills(&before_stats, expected_levels)?;
    let (refused, _, _) = training(&mut client, NonZeroU64::MAX, CommandStatus::Rejected).await?;
    let after_stats = general_stats_payload(&mut client).await?;
    verify_displayed_skills(&after_stats, expected_levels)?;
    let after_pool = displayed_pool(&after_stats)?;
    if !offered
        || refused != TrainingResult::REFUSED
        || client.join_snapshot().game_session_id != before_session
        || after_pool != before_pool
        || durable_training_state(clients.url, character).await? != before_training
        || client.session_mut().inventory() != Some(&inventory)
    {
        return Err(format!(
            "step=refusal observed=capability-offered:{offered},reply:{refused:?},pool-before:{before_pool},pool-after:{after_pool} need=capability-54-and-refused-result-without-state-delta"
        )
        .into());
    }
    verify_no_training_collateral(&mut client, before_position)?;
    require_unchanged_build(
        "invalid-handle refusal",
        &before_refusal,
        &durable_build_snapshot(clients.url, character).await?,
    )?;
    evidence("P14_CHECK step=1 status=PASS observed=capability-54");
    evidence("P14_CHECK step=2 status=PASS observed=rejected-frame,disposition-4,no-pool-delta");

    let from = tile(client.world_spatial().actor_position)?;
    let path = route(world, from, |at| adjacent(at, STATUE))
        .ok_or("step=walk-to-statue observed=no-reachable-pinned-statue")?;
    walk_first_attempt(&mut client, world, &path, &mut collateral).await?;
    let statue = map_statue_handle(&mut client, reference)?;
    if training_receipt(clients.url, character, before_session.as_bytes())
        .await?
        .is_some()
    {
        return Err("P14 statue session already had a training logout receipt".into());
    }
    let position = client.world_spatial().actor_position;
    collateral.begin(&mut client)?;
    require_unarmed_training(durable_training_state(clients.url, character).await?.1)?;
    let (selected, command_id, server_sequence) =
        training(&mut client, statue, CommandStatus::Accepted).await?;
    if selected.disposition != 3
        || selected.revision == 0
        || selected.charges != 0
        || selected.pool_seconds != MAX_TRAINING_POOL_SECONDS
    {
        return Err(format!(
            "step=select-statue observed={selected:?} need=disposition-3-nonzero-revision-and-pool"
        )
        .into());
    }
    verify_statue_close(
        &mut client,
        clients.url,
        position,
        command_id,
        server_sequence,
    )
    .await?;
    evidence(&format!(
        "P14_CHECK step=3 status=PASS observed=walked,statue-handle-{},disposition-3,revision-{},pool-seconds-{},server-ended-session-tls-close-notify",
        statue.get(),
        selected.revision,
        selected.pool_seconds,
    ));

    drop(client);
    let offline_until = tokio::time::Instant::now() + EARNED_TRAINING_WAIT;
    verdict::Harness::global().bounded_wait(offline_until, "offline-training");
    tokio::time::sleep_until(offline_until).await;
    let mut fresh = connect_character(&scope, 0xb5, 0).await?;
    let mut relog_collateral = TrainingCollateral::new(&fresh)?;
    relog_collateral.require_baseline(&mut fresh).await?;
    let (fresh_pool, settled_build) = verify_earned_settlement(
        &mut fresh,
        clients.url,
        character,
        before_session.as_bytes(),
        selected,
    )
    .await?;
    evidence(&format!(
        "P14_CHECK step=4 status=PASS observed=fresh-session,durable-pool-minutes-{fresh_pool}"
    ));
    let book =
        probe_training_book(&mut fresh, world, &bytes, &index, &mut relog_collateral).await?;
    require_unchanged_build(
        "training book exchange",
        &settled_build,
        &durable_build_snapshot(clients.url, character).await?,
    )?;
    let cleanup_session = fresh.join_snapshot().game_session_id;
    cleanup_logout(&mut fresh, clients.url, &mut relog_collateral, Some(&book)).await?;
    let receipt = training_receipt(clients.url, character, cleanup_session.as_bytes()).await?;
    require_unarmed_cleanup_receipt(receipt.as_ref())?;
    verify_cleanup_state(
        clients.url,
        character,
        cleanup_session.as_bytes(),
        &settled_build,
    )
    .await?;
    require_retained_book(book.handle, pinned_book_handle(&mut fresh, book.reference))?;
    evidence(
        "P14_CHECK step=5 status=PASS observed=book-training-instructions,clean-logout,durable-skills-unchanged",
    );
    Ok(())
}

fn durable_skill_levels(build: &str) -> TestResult<[i64; 8]> {
    let build: serde_json::Value = serde_json::from_str(build)?;
    let mut levels = [0; 8];
    for (level, field) in levels.iter_mut().zip([
        "magic_level",
        "fist_level",
        "club_level",
        "sword_level",
        "axe_level",
        "distance_level",
        "shielding_level",
        "fishing_level",
    ]) {
        *level = build[field]
            .as_i64()
            .ok_or_else(|| format!("P14 durable build missing {field}"))?;
    }
    Ok(levels)
}

async fn verify_cleanup_state(
    database_url: &str,
    character: &[u8; 16],
    session: &[u8; 16],
    before: &str,
) -> TestResult {
    use sqlx::Connection;
    let mut database = sqlx::PgConnection::connect(database_url).await?;
    let (online_seconds, pool_before, pool_after, after) =
        sqlx::query_as::<_, (i64, i32, i32, String)>(
            "SELECT greatest(0, (m.committed_at_us - s.training_created_at_us) / 1000000),
                    b.offline_pool_s_before, b.offline_pool_s_after, to_jsonb(live)::text
             FROM game_character_training_markers m
             JOIN game_character_build_receipts b USING (build_occurrence_id)
             JOIN game_durability_reconnect_sessions s
               ON s.game_session_id=m.game_session_id AND s.character_id=m.character_id
               AND s.character_lease_generation=m.lease_generation
             JOIN game_character_build_state live ON live.character_id=m.character_id
             WHERE m.character_id=encode($1,'hex')::uuid
               AND m.game_session_id=encode($2,'hex')::uuid AND m.cause='logout'
               AND s.training_created_at_us IS NOT NULL",
        )
        .bind(character.as_slice())
        .bind(session.as_slice())
        .fetch_one(&mut database)
        .await?;
    database.close().await?;
    verify_cleanup_build(before, &after, online_seconds, pool_before, pool_after)
}

fn verify_cleanup_build(
    before: &str,
    after: &str,
    online_seconds: i64,
    pool_before: i32,
    pool_after: i32,
) -> TestResult {
    fn build_values(build: &str) -> TestResult<serde_json::Map<String, serde_json::Value>> {
        let mut values: serde_json::Map<String, serde_json::Value> = serde_json::from_str(build)?;
        // Ordinary logout commits a new build occurrence and character revision.
        values.remove("committed_character_revision");
        values.remove("last_build_occurrence_id");
        Ok(values)
    }

    let mut expected = build_values(before)?;
    let recharged =
        (i64::from(pool_before) + online_seconds).min(i64::from(MAX_TRAINING_POOL_SECONDS));
    if expected.insert("offline_pool_s".into(), recharged.into()) != Some(pool_before.into())
        || i64::from(pool_after) != recharged
        || expected != build_values(after)?
    {
        return Err(format!(
            "P14 cleanup logout changed durable build: before={before}, after={after}"
        )
        .into());
    }
    Ok(())
}

async fn durable_build_snapshot(database_url: &str, character: &[u8; 16]) -> TestResult<String> {
    use sqlx::Connection;
    let mut database = sqlx::PgConnection::connect(database_url).await?;
    let build = sqlx::query_scalar(
        "SELECT to_jsonb(build)::text FROM game_character_build_state build
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_one(&mut database)
    .await?;
    database.close().await?;
    Ok(build)
}

fn require_unchanged_build(step: &str, before: &str, after: &str) -> TestResult {
    if before != after {
        return Err(
            format!("P14 {step} changed durable build: before={before}, after={after}").into(),
        );
    }
    Ok(())
}

fn require_unarmed_training(skill: i16) -> TestResult {
    if skill != -1 {
        return Err(format!("P14 expected unarmed training, found skill {skill}").into());
    }
    Ok(())
}

async fn verify_earned_settlement(
    fresh: &mut DevClientSession,
    database_url: &str,
    character: &[u8; 16],
    previous: &[u8; 16],
    selected: TrainingResult,
) -> TestResult<(u16, String)> {
    use sqlx::Connection;
    let mut database = sqlx::PgConnection::connect(database_url).await?;
    let fresh_session = fresh.join_snapshot().game_session_id;
    let (elapsed, pool, distance, shielding, unrelated, settled_build) = sqlx::query_as::<_, (i64, Vec<i32>, Vec<i64>, Vec<i64>, Vec<i64>, String)>(
        "SELECT (s.training_created_at_us - prior.committed_at_us) / 1000000,
                ARRAY[b.offline_pool_s_after, live.offline_pool_s, old.offline_skill_before::integer, old.offline_skill_after::integer],
                ARRAY[old.distance_level_after::bigint, old.distance_tries_after,
                      b.distance_level_after::bigint, b.distance_tries_after,
                      live.distance_level::bigint, live.distance_tries],
                ARRAY[old.shielding_level_after::bigint, old.shielding_tries_after,
                      b.shielding_level_after::bigint, b.shielding_tries_after,
                      live.shielding_level::bigint, live.shielding_tries],
                ARRAY[old.magic_level_before::bigint, old.mana_spent_before, old.fist_level_before::bigint, old.fist_tries_before, old.club_level_before::bigint, old.club_tries_before, old.sword_level_before::bigint, old.sword_tries_before, old.axe_level_before::bigint, old.axe_tries_before, old.fishing_level_before::bigint, old.fishing_tries_before,
                      old.magic_level_after::bigint, old.mana_spent_after, old.fist_level_after::bigint, old.fist_tries_after, old.club_level_after::bigint, old.club_tries_after, old.sword_level_after::bigint, old.sword_tries_after, old.axe_level_after::bigint, old.axe_tries_after, old.fishing_level_after::bigint, old.fishing_tries_after,
                      b.magic_level_before::bigint, b.mana_spent_before, b.fist_level_before::bigint, b.fist_tries_before, b.club_level_before::bigint, b.club_tries_before, b.sword_level_before::bigint, b.sword_tries_before, b.axe_level_before::bigint, b.axe_tries_before, b.fishing_level_before::bigint, b.fishing_tries_before,
                      b.magic_level_after::bigint, b.mana_spent_after, b.fist_level_after::bigint, b.fist_tries_after, b.club_level_after::bigint, b.club_tries_after, b.sword_level_after::bigint, b.sword_tries_after, b.axe_level_after::bigint, b.axe_tries_after, b.fishing_level_after::bigint, b.fishing_tries_after,
                      live.magic_level::bigint, live.mana_spent, live.fist_level::bigint, live.fist_tries, live.club_level::bigint, live.club_tries, live.sword_level::bigint, live.sword_tries, live.axe_level::bigint, live.axe_tries, live.fishing_level::bigint, live.fishing_tries], to_jsonb(live)::text
         FROM game_character_training_markers m
         JOIN game_character_build_receipts b USING (build_occurrence_id)
         JOIN game_character_build_state live ON live.character_id=m.character_id
         JOIN game_durability_reconnect_sessions s ON s.game_session_id=m.game_session_id
          AND s.character_id=m.character_id AND s.character_lease_generation=m.lease_generation
         JOIN game_character_training_markers prior ON prior.game_session_id=s.training_predecessor_session
          AND prior.character_id=m.character_id
         JOIN game_character_build_receipts old ON old.build_occurrence_id=prior.build_occurrence_id
         WHERE m.character_id=encode($1,'hex')::uuid
           AND prior.game_session_id=encode($2,'hex')::uuid AND prior.cause='logout'
           AND m.game_session_id=encode($3,'hex')::uuid AND m.cause='offline_settlement'
           AND b.cause='offline_settlement' AND m.selected_skill=-1
           AND prior.selected_skill=5
           AND old.committed_character_revision::text=$4
           AND old.offline_pool_s_after=$5 AND b.offline_pool_s_before=$5
           AND b.offline_skill_before=5 AND b.offline_skill_after=-1 AND live.offline_skill=-1
           AND (b.distance_level_before,b.distance_tries_before,b.shielding_level_before,b.shielding_tries_before)
               = (old.distance_level_after,old.distance_tries_after,old.shielding_level_after,old.shielding_tries_after)",
    )
    .bind(character.as_slice())
    .bind(previous.as_slice())
    .bind(fresh_session.as_bytes().as_slice())
    .bind(selected.revision.to_string())
    .bind(i32::try_from(selected.pool_seconds)?)
    .fetch_optional(&mut database)
    .await?
    .ok_or("P14 missing fresh earned settlement linked to the Distance logout")?;
    check_logout_and_unrelated_skills(&pool, &unrelated)?;
    let stats = general_stats_payload(fresh).await?;
    let live = unrelated
        .get(48..60)
        .ok_or("P14 missing live skill levels")?;
    verify_displayed_skills(
        &stats,
        [
            live[0],
            live[2],
            live[4],
            live[6],
            live[8],
            distance[4],
            shielding[4],
            live[10],
        ],
    )?;
    let displayed = u16::from_le_bytes(stats[31..33].try_into()?);
    check_earned_training(elapsed, &pool[..2], &distance, &shielding, displayed)?;
    Ok((displayed, settled_build))
}

fn check_logout_and_unrelated_skills(pool_and_selection: &[i32], progress: &[i64]) -> TestResult {
    let [_, _, skill_before, 5] = pool_and_selection else {
        return Err("P14 logout receipt must select Distance".into());
    };
    require_unarmed_training(i16::try_from(*skill_before)?)?;
    // Magic, Fist, Club, Sword, Axe and Fishing, each as a level/progress pair.
    let mut phases = progress.chunks_exact(12);
    let baseline = phases
        .next()
        .ok_or("P14 missing unrelated skill baseline")?;
    if !phases.remainder().is_empty() || phases.len() != 4 || phases.any(|phase| phase != baseline)
    {
        return Err("P14 logout or settlement changed unrelated skill progress".into());
    }
    Ok(())
}

fn check_earned_training(
    elapsed: i64,
    pool: &[i32],
    distance: &[i64],
    shielding: &[i64],
    displayed: u16,
) -> TestResult {
    let trained = elapsed - 600;
    // This journey exercises the starter's first minute of earned practice.
    // Distance gets 12 tries/minute and Shielding one try per four seconds.
    // Both remain below the first level-up threshold in this observation window.
    if !(60..=120).contains(&trained) {
        return Err(format!("P14 earned training elapsed {elapsed}s outside 660..=720s").into());
    }
    let expected_pool = 43_200 - i32::try_from(trained)?;
    let distance_gain = trained / 5;
    let shielding_gain = trained / 4;
    if pool != [expected_pool; 2]
        || i32::from(displayed) != expected_pool / 60
        || distance != [10, 0, 10, distance_gain, 10, distance_gain]
        || shielding != [10, 0, 10, shielding_gain, 10, shielding_gain]
    {
        return Err(format!(
            "P14 earned {trained}s expected pool={expected_pool}, Distance={distance_gain}, Shielding={shielding_gain}; observed pool={pool:?} displayed={displayed} Distance={distance:?} Shielding={shielding:?}"
        ).into());
    }
    Ok(())
}

pub(super) async fn verify_cleanup_logout(
    client: &mut DevClientSession,
    database_url: &str,
    collateral: &mut TrainingCollateral,
) -> TestResult {
    cleanup_logout(client, database_url, collateral, None).await
}

fn require_unarmed_cleanup_receipt(receipt: Option<&TrainingReceipt>) -> TestResult {
    match receipt {
        Some((_, _, -1, -1, -1)) => Ok(()),
        _ => Err(
            format!("P14 book cleanup must commit an unarmed logout, observed {receipt:?}").into(),
        ),
    }
}

async fn cleanup_logout(
    client: &mut DevClientSession,
    database_url: &str,
    collateral: &mut TrainingCollateral,
    book: Option<&BookExchange>,
) -> TestResult {
    let position = client.world_spatial().actor_position;
    if book.is_some() {
        verify_training_collateral(client, position, book)?;
    } else {
        collateral.begin(client)?;
    }
    harness_support::asserted_logout(client, database_url).await?;
    verify_training_collateral(client, position, book)
}

pub(super) async fn verify_training_relog(
    fresh: &mut DevClientSession,
    database_url: &str,
    character: &[u8; 16],
    before_session: [u8; 16],
    selected: TrainingResult,
) -> TestResult<(u16, i16)> {
    let fresh_pool = general_stats(fresh).await?;
    let (revision, pool_seconds, before_skill, selected_skill, after_skill) =
        training_receipt(database_url, character, &before_session)
            .await?
            .ok_or("P14 training logout receipt absent after relog")?;
    if revision.parse::<u64>()? != selected.revision
        || u32::try_from(pool_seconds)? != selected.pool_seconds
        || before_skill != -1
        || !(0..=5).contains(&selected_skill)
        || after_skill != selected_skill
    {
        return Err(format!(
            "P14 durable training receipt revision={revision} pool={pool_seconds} skill={before_skill}->{after_skill} selected_skill={selected_skill} reply={selected:?}"
        ).into());
    }

    if fresh.join_snapshot().game_session_id.as_bytes() == &before_session
        || !matches_short_offline_pool(selected.pool_seconds, fresh_pool)
    {
        return Err(format!(
            "step=fresh-admission observed=session={:?},pool-minutes={fresh_pool},selected-pool-seconds={} need=new-session-with-durable-pool",
            fresh.join_snapshot().game_session_id,
            selected.pool_seconds
        )
        .into());
    }
    verify_fresh_settlement(
        database_url,
        character,
        &before_session,
        fresh.join_snapshot().game_session_id.as_bytes(),
        selected.pool_seconds,
    )
    .await?;
    Ok((fresh_pool, selected_skill))
}

async fn verify_fresh_settlement(
    database_url: &str,
    character: &[u8; 16],
    previous_session: &[u8; 16],
    fresh_session: &[u8; 16],
    pool: u32,
) -> TestResult {
    use sqlx::Connection;
    let mut database = sqlx::PgConnection::connect(database_url).await?;
    let proof = sqlx::query_as::<_, (bool, bool, bool)>(
        "SELECT m.committed_at_us >= prior.committed_at_us
                AND m.committed_at_us - prior.committed_at_us < 600000000,
                (b.offline_pool_s_before, b.offline_pool_s_after, b.offline_skill_before, b.offline_skill_after,
                 live.offline_pool_s, live.offline_skill) = ($4,$4,5,-1,$4,-1),
                (b.distance_level_before, b.distance_tries_before, b.distance_level_after, b.distance_tries_after,
                 live.distance_level, live.distance_tries,
                 b.shielding_level_before, b.shielding_tries_before, b.shielding_level_after, b.shielding_tries_after,
                 live.shielding_level, live.shielding_tries) =
                (old.distance_level_after, old.distance_tries_after, old.distance_level_after, old.distance_tries_after,
                 old.distance_level_after, old.distance_tries_after,
                 old.shielding_level_after, old.shielding_tries_after, old.shielding_level_after, old.shielding_tries_after,
                 old.shielding_level_after, old.shielding_tries_after)
         FROM game_character_training_markers m
         JOIN game_character_build_receipts b USING (build_occurrence_id)
         JOIN game_character_build_state live ON live.character_id=m.character_id
         JOIN game_character_training_markers prior ON prior.character_id=m.character_id
         JOIN game_character_build_receipts old ON old.build_occurrence_id=prior.build_occurrence_id
         WHERE m.character_id=encode($1,'hex')::uuid
           AND prior.game_session_id=encode($2,'hex')::uuid AND prior.cause='logout'
           AND m.game_session_id=encode($3,'hex')::uuid AND m.cause='offline_settlement'
           AND b.cause='offline_settlement' AND m.selected_skill=-1",
    )
    .bind(character.as_slice())
    .bind(previous_session.as_slice())
    .bind(fresh_session.as_slice())
    .bind(i32::try_from(pool)?)
    .fetch_optional(&mut database)
    .await?;
    validate_settlement(proof)
}

fn validate_settlement(proof: Option<(bool, bool, bool)>) -> TestResult {
    if proof != Some((true, true, true)) {
        return Err(format!(
            "P14 fresh settlement (short interval, pool/selection, Distance/Shielding): {proof:?}"
        )
        .into());
    }
    Ok(())
}

type TrainingReceipt = (String, i32, i16, i16, i16);

pub(super) async fn training_receipt(
    database_url: &str,
    character: &[u8; 16],
    session: &[u8; 16],
) -> TestResult<Option<TrainingReceipt>> {
    use sqlx::Connection;

    let mut database = sqlx::PgConnection::connect(database_url).await?;
    let receipt = sqlx::query_as::<_, TrainingReceipt>(
        "SELECT b.committed_character_revision::text, b.offline_pool_s_after,
                b.offline_skill_before, m.selected_skill, b.offline_skill_after
         FROM game_character_training_markers m
         JOIN game_character_build_receipts b USING (build_occurrence_id)
         WHERE m.character_id=encode($1,'hex')::uuid
           AND m.game_session_id=encode($2,'hex')::uuid AND m.cause='logout'",
    )
    .bind(character.as_slice())
    .bind(session.as_slice())
    .fetch_optional(&mut database)
    .await?;
    database.close().await?;
    Ok(receipt)
}

struct BookExchange {
    reference: NonZeroU32,
    handle: ItemHandle,
    map: WorldMapViewSnapshot,
}

async fn probe_training_book(
    client: &mut DevClientSession,
    world: &BundleWorld,
    bytes: &[u8],
    index: &crate::content::item_ref::ItemDefinitionIndex,
    collateral: &mut TrainingCollateral,
) -> TestResult<BookExchange> {
    let reference = index.definition_ref("Item", BOOK, "definition-r1")
        .ok_or("step=offline-training-book observed=unindexed-i11441; source:content/items/definitions/items-01000-01499.json:1")?;
    verify_book_placement(bytes, reference)?;
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        adjacent(at, BOOK_POSITION)
    }).ok_or("step=offline-training-book observed=no-reachable-i11441-placement; source:content/items/definitions/items-01000-01499.json:1")?;
    collateral.begin(client)?;
    walk_first_attempt(client, world, &path, collateral).await?;
    let handle = pinned_book_handle(client, reference)
        .ok_or("step=offline-training-book observed=no-live-i11441-handle")?;
    use oteryn_protocol_oteryn::{server_modal as modal, world_object::UseDisposition};
    if !client
        .selected_capabilities()
        .contains(&modal::CAPABILITY_SERVER_MODAL_V1)
    {
        return Err("step=offline-training-book need=server-modal-capability; source:crates/protocol-oteryn/src/server_modal.rs:2".into());
    }
    if book_modal(client).await? != modal::Reply::None {
        return Err("step=offline-training-book modal already open before use".into());
    }
    let position = client.world_spatial().actor_position;
    collateral.begin(client)?;
    let map = client
        .session_mut()
        .world_map_snapshot()
        .ok_or("missing map before book use")?;
    let book = BookExchange {
        reference,
        handle,
        map,
    };
    let observed = client.use_item(handle).await?;
    if observed.status != CommandStatus::Accepted
        || observed.disposition != UseDisposition::Committed
    {
        return Err(format!("step=offline-training-book observed=use-status-{:?},disposition-{:?} need=committed-map-book-use", observed.status, observed.disposition).into());
    }
    let reply = book_modal(client).await?;
    let default_button = client
        .selected_capabilities()
        .contains(&modal::CAPABILITY_SERVER_MODAL_DEFAULTS_V1)
        .then_some(1);
    if !instructional_dialog(&reply, default_button) {
        return Err(format!(
            "step=offline-training-book observed={reply:?} need=map-book-instruction-dialog"
        )
        .into());
    }
    verify_training_collateral(client, position, Some(&book))?;
    require_retained_book(handle, pinned_book_handle(client, reference))?;
    Ok(book)
}

fn adjacent(a: TilePos, b: TilePos) -> bool {
    a.floor == b.floor && a.x.abs_diff(b.x).max(a.y.abs_diff(b.y)) <= 1
}

fn verify_book_placement(bytes: &[u8], reference: NonZeroU32) -> TestResult {
    let mut count = 0;
    oteryn_world_bundle::bundle::visit(bytes, |manifest, sector| {
        for tile in sector.tiles {
            if (tile.x, tile.y, sector.floor)
                == (BOOK_POSITION.x, BOOK_POSITION.y, BOOK_POSITION.floor)
            {
                count += tile
                    .items
                    .iter()
                    .filter(|item| {
                        item.depth == 0
                            && reference.get() == manifest.palette[item.palette as usize].id + 1
                            && item.attrs.text.as_deref().is_some_and(complete_book_text)
                    })
                    .count();
            }
        }
        Ok(())
    })?;
    if count != 1 {
        return Err(format!(
            "P14 expected one complete {BOOK} at {BOOK_POSITION:?}, found {count}"
        )
        .into());
    }
    Ok(())
}

fn pinned_book_handle(client: &mut DevClientSession, reference: NonZeroU32) -> Option<ItemHandle> {
    let snapshot = client.session_mut().world_map_snapshot()?;
    let player = tile(client.world_spatial().actor_position).ok()?;
    if !adjacent(player, BOOK_POSITION) {
        return None;
    }
    book_handle_at(&snapshot.tiles, reference)
}

fn require_retained_book(expected: ItemHandle, observed: Option<ItemHandle>) -> TestResult {
    if observed != Some(expected) {
        return Err(format!(
            "P14 pinned book handle changed after use: expected {expected}, observed {observed:?}"
        )
        .into());
    }
    Ok(())
}

fn book_handle_at(
    tiles: &[oteryn_protocol_oteryn::world_map::MapTile],
    reference: NonZeroU32,
) -> Option<ItemHandle> {
    let mut handles = tiles
        .iter()
        .filter(|entry| tile(entry.position).is_ok_and(|at| at == BOOK_POSITION))
        .flat_map(|entry| &entry.items)
        .filter_map(|item| match (item.definition, item.origin) {
            (MapDefinition::Item(actual), MapOrigin::Handle(handle)) if actual == reference => {
                Some(handle)
            }
            _ => None,
        });
    let handle = handles.next()?;
    handles.next().is_none().then_some(handle)
}

pub(super) struct TrainingCollateral {
    capacity: CapacityAssertions,
    capacity_seen: bool,
}

impl TrainingCollateral {
    pub(super) fn new(client: &DevClientSession) -> TestResult<Self> {
        let sequence = client
            .last_server_sequence()
            .checked_add(1)
            .ok_or("capacity sequence overflow")?;
        Self::at_admission(client.selected_capabilities(), sequence)
    }

    fn at_admission(capabilities: &[u32], sequence: u64) -> TestResult<Self> {
        // Starter fixture: 600 oz capacity and 222.70 oz carried.
        let capacity = CapacityAssertions::new(
            capabilities,
            InventoryCapacity {
                capacity: 60_000,
                free: 37_730,
            },
            22_270,
            sequence,
        )?;
        Ok(Self {
            capacity,
            capacity_seen: false,
        })
    }

    fn observe_capacity(&mut self, capacity: InventoryCapacity, sequence: u64) -> TestResult {
        self.capacity
            .observe_capacity(capacity, sequence, &mut None)?;
        if std::mem::replace(&mut self.capacity_seen, true) {
            return Err("P14 received another inventory capacity publication".into());
        }
        Ok(())
    }

    pub(super) async fn require_baseline(&mut self, client: &mut DevClientSession) -> TestResult {
        let until = tokio::time::Instant::now() + Duration::from_secs(10);
        loop {
            self.begin(client)?;
            if self.capacity_seen {
                return Ok(());
            }
            let remaining = until.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return Err("P14 missing pre-exchange inventory capacity".into());
            }
            client
                .service_liveness(remaining.min(Duration::from_millis(250)))
                .await?;
        }
    }

    pub(super) fn begin(&mut self, client: &mut DevClientSession) -> TestResult {
        use oteryn_dev_client::native_session::SessionEvent;
        for event in client.take_events() {
            if let SessionEvent::InventoryCapacity(delta) = event {
                self.observe_capacity(delta.value, delta.server_sequence)?;
            }
        }
        if !client.take_duplicate_outcomes().is_empty() {
            return Err("P14 received a duplicate command outcome before the exchange".into());
        }
        Ok(())
    }
}

pub(super) async fn verify_statue_close(
    client: &mut DevClientSession,
    database_url: &str,
    position: ActorPosition,
    command_id: u64,
    server_sequence: u64,
) -> TestResult {
    harness_support::asserted_implicit_logout(client, database_url, command_id, server_sequence)
        .await?;
    verify_no_training_collateral(client, position)
}

pub(super) fn verify_no_training_collateral(
    client: &mut DevClientSession,
    position: ActorPosition,
) -> TestResult {
    verify_training_collateral(client, position, None)
}

fn verify_unchanged_book_map(
    before: &WorldMapViewSnapshot,
    delta: &WorldMapViewDelta,
) -> TestResult {
    if delta.header != before.header
        || !delta.cleared.is_empty()
        || delta.tiles.iter().any(|tile| !before.tiles.contains(tile))
    {
        return Err("P14 book exchange changed the visible map".into());
    }
    Ok(())
}

fn verify_training_collateral(
    client: &mut DevClientSession,
    position: ActorPosition,
    book: Option<&BookExchange>,
) -> TestResult {
    use oteryn_dev_client::native_session::SessionEvent;
    for event in client.take_events() {
        if let Some(book) = book {
            match &event {
                SessionEvent::WorldMap(delta) => {
                    verify_unchanged_book_map(&book.map, &delta.value)?
                }
                SessionEvent::WorldMapSnapshot(snapshot) if snapshot.value != book.map => {
                    return Err("P14 book exchange replaced the visible map".into());
                }
                _ => {}
            }
        }
        let changed = match &event {
            SessionEvent::WorldSpatial(delta) => delta.value.actor_position != position,
            SessionEvent::WorldSpatialEntities(delta) => delta.value.actor_position != position,
            SessionEvent::InventoryCapacity(_) => true,
            SessionEvent::Inventory(_)
            | SessionEvent::OpenContainer(_)
            | SessionEvent::ContainerViews(_)
            | SessionEvent::AchievementEarned(_) => true,
            _ => false,
        };
        if changed {
            return Err(format!("P14 statue exchange changed unrelated state: {event:?}").into());
        }
    }
    if client.world_spatial().actor_position != position
        || !client.take_duplicate_outcomes().is_empty()
    {
        return Err("P14 statue exchange changed position or received a duplicate outcome".into());
    }
    Ok(())
}

pub(super) async fn walk_first_attempt(
    client: &mut DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
    collateral: &mut TrainingCollateral,
) -> TestResult {
    for &direction in path {
        let before = tile(client.world_spatial().actor_position)?;
        let expected = destination(world, before, direction);
        let outcome = client.step(direction).await?;
        let actual = tile(client.world_spatial().actor_position)?;
        if outcome.disposition != StepDisposition::Moved {
            evidence(&format!(
                "P14_ROUTE_REFUSAL direction={direction:?} from={before:?} expected={expected:?} command_id={} server_sequence={} reply={outcome:?}",
                outcome.command_id, outcome.result_server_sequence
            ));
        }
        if outcome.disposition == StepDisposition::Blocked {
            use oteryn_dev_client::EntityKind;
            let occupants = client
                .world_entities()
                .into_iter()
                .flat_map(|entities| entities.others())
                .filter(|entity| {
                    matches!(
                        entity.kind,
                        EntityKind::Creature | EntityKind::Npc | EntityKind::Player
                    )
                })
                .filter_map(|entity| {
                    let position = tile(entity.position).ok()?;
                    (Some(position) == expected).then_some(entity.entity)
                });
            let occupant = harness_support::route_occupant(actual == before, occupants)?;
            return Err(
                format!("P14 planned route blocked by {occupant:?} at {expected:?}").into(),
            );
        }
        if outcome.disposition != StepDisposition::Moved
            || outcome.world_spatial_delta.is_none()
            || Some(actual) != expected
        {
            return Err(format!(
                "P14 first step direction={direction:?} from={before:?} expected={expected:?} actual={actual:?} server_sequence={} outcome={outcome:?}",
                client.last_server_sequence(),
            )
            .into());
        }
        verdict::Harness::global().progress("walk");
        collateral.begin(client)?;
    }
    Ok(())
}

pub(super) fn offline_status_matches(actual: CommandStatus, expected: CommandStatus) -> bool {
    actual == expected
}

async fn training(
    client: &mut DevClientSession,
    target: ItemHandle,
    expected: CommandStatus,
) -> TestResult<(TrainingResult, u64, u64)> {
    let payload = offline_payload(target);
    oteryn_protocol_oteryn::loop_training::decode_offline_training(&payload)
        .map_err(|error| format!("offline training encode: {error:?}"))?;
    let reply = client
        .session_mut()
        .gated_command(
            CAPABILITY_TRAINING_V1,
            COMMAND_TYPE_OFFLINE_TRAINING,
            &payload,
        )
        .await?;
    if !offline_status_matches(reply.status, expected) {
        return Err(format!(
            "step=offline-training-command observed=status:{:?},typed:{:?},command_id={},server_sequence={},payload:{:?} need=status:{expected:?}-with-training-result",
            reply.status, decode_training_result(&reply.payload), reply.command_id, reply.server_sequence, reply.payload
        )
        .into());
    }
    let result = decode_training_result(&reply.payload).ok_or_else(|| {
        format!(
            "step=offline-training-reply malformed payload={:?}",
            reply.payload
        )
    })?;
    if reply.status == CommandStatus::Rejected {
        evidence(&format!(
            "P14_REFUSAL command_id={} server_sequence={} result={result:?}",
            reply.command_id, reply.server_sequence
        ));
    }
    Ok((result, reply.command_id, reply.server_sequence))
}

pub(super) fn offline_payload(target: ItemHandle) -> Vec<u8> {
    let mut payload = vec![8];
    push_varint(&mut payload, target.get());
    payload
}

fn push_varint(output: &mut Vec<u8>, mut value: u64) {
    while value >= 128 {
        output.push((value as u8 & 127) | 128);
        value >>= 7;
    }
    output.push(value as u8);
}

fn decode_training_result(bytes: &[u8]) -> Option<TrainingResult> {
    if bytes.len() > oteryn_protocol_oteryn::loop_training::MAX_TRAINING_RESULT_BYTES {
        return None;
    }
    let mut values = [None; 4];
    let mut cursor = 0;
    while cursor < bytes.len() {
        let tag = *bytes.get(cursor)?;
        cursor += 1;
        if !matches!(tag, 8 | 16 | 24 | 32) {
            return None;
        }
        let slot = &mut values[usize::from(tag / 8 - 1)];
        if slot.is_some() {
            return None;
        }
        let mut value = 0u64;
        let mut complete = false;
        for shift in (0..70).step_by(7) {
            let byte = *bytes.get(cursor)?;
            cursor += 1;
            if shift == 63 && byte > 1 {
                return None;
            }
            value |= u64::from(byte & 127) << shift;
            if byte & 128 == 0 {
                complete = true;
                break;
            }
        }
        if !complete {
            return None;
        }
        *slot = Some(value);
    }
    let result = TrainingResult {
        disposition: u8::try_from(values[0]?).ok()?,
        revision: values[1]?,
        pool_seconds: u32::try_from(values[2]?).ok()?,
        charges: u32::try_from(values[3]?).ok()?,
    };
    (oteryn_protocol_oteryn::loop_training::encode_training_result(result).ok()? == bytes)
        .then_some(result)
}

pub(super) async fn prepare_premium(client: &mut DevClientSession, row: &str) -> TestResult {
    use oteryn_protocol_oteryn::{character_info, premium_overview};

    character_prep::grant_premium(client).await?;
    let reply = client
        .session_mut()
        .gated_command(
            character_info::CAPABILITY_CHARACTER_INFO_V1,
            character_info::COMMAND_TYPE_CHARACTER_INFO,
            &[premium_overview::OPERATION],
        )
        .await?;
    let overview = premium_overview::Overview::decode(&reply.payload)
        .ok_or("P14 Premium overview malformed")?;
    if reply.status != CommandStatus::Accepted
        || overview.state != premium_overview::State::Active
        || overview.valid_for_us == 0
    {
        return Err(format!(
            "P14 Premium fixture status={:?} state={:?} valid_for_us={}",
            reply.status, overview.state, overview.valid_for_us
        )
        .into());
    }
    evidence(&format!(
        "P14_FIXTURE row={row} account=q_p14 premium=active authority_revision={} valid_for_us={}",
        overview.authority_revision, overview.valid_for_us
    ));
    Ok(())
}

pub(super) async fn general_stats(client: &mut DevClientSession) -> TestResult<u16> {
    let payload = general_stats_payload(client).await?;
    displayed_pool(&payload)
}

fn displayed_pool(payload: &[u8]) -> TestResult<u16> {
    Ok(u16::from_le_bytes(
        payload
            .get(31..33)
            .ok_or("P14 General Stats missing pool")?
            .try_into()?,
    ))
}

fn verify_displayed_skills(payload: &[u8], expected: [i64; 8]) -> TestResult {
    let pairs = payload
        .get(13..29)
        .ok_or("P14 General Stats missing skills")?;
    for (index, (bytes, level)) in pairs.chunks_exact(2).zip(expected).enumerate() {
        let displayed = u16::from_le_bytes(bytes.try_into()?);
        if i64::from(displayed) != level {
            return Err(format!(
                "P14 General Stats skill {index} expected {level}, displayed {displayed}"
            )
            .into());
        }
    }
    Ok(())
}

async fn general_stats_payload(client: &mut DevClientSession) -> TestResult<Vec<u8>> {
    use oteryn_protocol_oteryn::cyclopedia_character::{self as wire, CharacterTab};
    let reply = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
            388,
            &[CharacterTab::GeneralStats as u8, 0, 0, 1],
        )
        .await?;
    if reply.status != CommandStatus::Accepted
        || general_stats::validate(&reply.payload, general_stats::selected(client)).is_err()
        || reply.payload[0] != CharacterTab::GeneralStats as u8
    {
        return Err(format!(
            "step=general-stats observed=status:{:?},payload-len:{} need=accepted-negotiated-general-stats",
            reply.status,
            reply.payload.len()
        )
        .into());
    }
    Ok(reply.payload)
}

async fn book_modal(
    client: &mut DevClientSession,
) -> TestResult<oteryn_protocol_oteryn::server_modal::Reply> {
    use oteryn_protocol_oteryn::server_modal as modal;
    let reply = client
        .session_mut()
        .gated_command(
            modal::CAPABILITY_SERVER_MODAL_V1,
            modal::COMMAND_TYPE_SERVER_MODAL_QUERY,
            &[],
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "step=offline-training-book modal query status={:?}",
            reply.status
        )
        .into());
    }
    if client
        .selected_capabilities()
        .contains(&modal::input::CAPABILITY_SERVER_MODAL_INPUT_V1)
    {
        let (reply, input) = modal::input::decode_reply_with_input(&reply.payload)?;
        if input.is_some() {
            return Err("training book asked for input".into());
        }
        Ok(reply)
    } else {
        modal::Reply::decode(&reply.payload).map_err(Into::into)
    }
}

fn complete_book_text(text: &str) -> bool {
    use sha2::{Digest, Sha256};
    <[u8; 32]>::from(Sha256::digest(text.as_bytes())) == BOOK_TEXT_SHA256
}

fn book_controls(
    dialog: &oteryn_protocol_oteryn::server_modal::Dialog,
    default_button: Option<u8>,
) -> bool {
    dialog.id == 1
        && dialog.choices.is_empty()
        && matches!(dialog.buttons.as_slice(), [(1, label)] if label == "Close")
        && dialog.default_button == default_button
        && dialog.cancel_button == Some(1)
        && dialog.image.is_none()
}

fn instructional_dialog(
    reply: &oteryn_protocol_oteryn::server_modal::Reply,
    default_button: Option<u8>,
) -> bool {
    use oteryn_protocol_oteryn::server_modal::Reply;
    let Reply::Dialog(dialog) = reply else {
        return false;
    };
    dialog.title == "Information on Offline Training"
        && complete_book_text(&dialog.message)
        && book_controls(dialog, default_button)
}

#[cfg(test)]
mod tests {
    #[test]
    fn rejects_wrong_displayed_distance_and_armed_cleanup() -> TestResult {
        use oteryn_protocol_oteryn::cyclopedia_character::{GeneralStats, TabView};
        let mut stats = GeneralStats {
            skills: [10, 10, 10, 10, 11, 10, 10],
            offline_training_minutes: 718,
            ..Default::default()
        };
        let refusal_build = r#"{"magic_level":0,"fist_level":10,"club_level":10,"sword_level":10,"axe_level":10,"distance_level":10,"shielding_level":10,"fishing_level":10}"#;
        let refusal_levels = durable_skill_levels(refusal_build)?;
        stats.offline_training_minutes = 720;
        let payload = TabView::GeneralStats(stats)
            .encode()
            .map_err(|_| "stats encode")?;
        general_stats::validate(&payload, false)?;
        assert_eq!(displayed_pool(&payload)?, 720);
        assert!(verify_displayed_skills(&payload, refusal_levels).is_err());
        let before = r#"{"distance_tries":12,"offline_pool_s":43139,"last_build_occurrence_id":"old","committed_character_revision":7}"#;
        let after = r#"{"distance_tries":12,"offline_pool_s":43144,"last_build_occurrence_id":"new","committed_character_revision":8}"#;
        verify_cleanup_build(before, after, 5, 43_139, 43_144)?;
        assert!(
            verify_cleanup_build(before, &after.replace(":12", ":13"), 5, 43_139, 43_144).is_err()
        );
        assert!(verify_cleanup_build(before, after, 5, 43_139, 43_200).is_err());
        assert!(require_unarmed_cleanup_receipt(Some(&("7".into(), 43_139, -1, 5, 5))).is_err());
        assert!(require_unarmed_cleanup_receipt(None).is_err());
        require_unarmed_cleanup_receipt(Some(&("7".into(), 43_139, -1, -1, -1)))
    }

    #[test]
    fn initial_pool_rejects_an_incorrect_display_even_with_full_durable_pool() -> TestResult {
        verify_initial_pool(43_200, 720)?;
        assert!(verify_initial_pool(43_200, 719).is_err());
        assert!(verify_initial_pool(43_199, 719).is_err());
        Ok(())
    }

    #[test]
    fn rejects_durable_mutations_from_refusal_and_book() -> super::TestResult {
        let refused = r#"{"offline_pool_s":43200,"offline_skill":-1,"sword_tries":0}"#;
        require_unchanged_build("invalid-handle refusal", refused, refused)?;
        assert!(
            require_unchanged_build(
                "invalid-handle refusal",
                refused,
                r#"{"offline_pool_s":43200,"offline_skill":-1,"sword_tries":1}"#,
            )
            .is_err()
        );
        let settled = r#"{"offline_pool_s":43139,"offline_skill":-1,"distance_tries":12}"#;
        require_unchanged_build("training book exchange", settled, settled)?;
        assert!(
            require_unchanged_build(
                "training book exchange",
                settled,
                r#"{"offline_pool_s":43200,"offline_skill":-1,"distance_tries":12}"#,
            )
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn rejects_prearmed_logout_and_an_extra_sword_try() -> super::TestResult {
        assert!(require_unarmed_training(5).is_err());
        let mut progress = [0; 60];
        check_logout_and_unrelated_skills(&[43_139, 43_139, -1, 5], &progress)?;
        assert!(check_logout_and_unrelated_skills(&[43_139, 43_139, 5, 5], &progress).is_err());
        assert!(check_logout_and_unrelated_skills(&[43_139, 43_139, -1, -1], &progress).is_err());
        // Grant one Sword try in both the settlement receipt and live build.
        progress[3 * 12 + 7] = 1;
        progress[4 * 12 + 7] = 1;
        assert!(check_logout_and_unrelated_skills(&[43_139, 43_139, -1, 5], &progress).is_err());
        Ok(())
    }

    #[test]
    fn collateral_requires_the_first_capacity_publication_exactly_once() -> super::TestResult {
        let mut collateral = super::TrainingCollateral::at_admission(&[], 2)?;
        let capacity = oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity {
            capacity: 60_000,
            free: 37_730,
        };
        assert!(
            collateral
                .observe_capacity(
                    oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity {
                        free: 37_729,
                        ..capacity
                    },
                    2,
                )
                .is_err()
        );
        assert!(collateral.observe_capacity(capacity, 3).is_err());
        collateral.observe_capacity(capacity, 2)?;
        assert!(collateral.observe_capacity(capacity, 3).is_err());
        Ok(())
    }

    #[test]
    fn requires_the_complete_global_book_transcript() {
        use oteryn_protocol_oteryn::server_modal::{Dialog, Reply};
        let dialog = Dialog {
            id: 1,
            title: "Information on Offline Training".into(),
            message: "Use a statue to log out and train while offline.".into(),
            choices: vec![],
            buttons: vec![(1, "Close".into())],
            default_button: Some(1),
            cancel_button: Some(1),
            image: None,
        };
        assert!(!super::instructional_dialog(
            &Reply::Dialog(dialog),
            Some(1)
        ));
    }

    #[test]
    fn book_controls_reject_an_action_button() {
        use oteryn_protocol_oteryn::server_modal::Dialog;
        let mut dialog = Dialog {
            id: 1,
            title: "Information on Offline Training".into(),
            message: String::new(),
            choices: vec![],
            buttons: vec![(1, "Close".into())],
            default_button: Some(1),
            cancel_button: Some(1),
            image: None,
        };
        assert!(book_controls(&dialog, Some(1)));
        dialog.buttons.push((2, "Train".into()));
        assert!(!book_controls(&dialog, Some(1)));
    }

    #[test]
    fn earned_relog_rejects_a_default_pool_and_missing_skill_gains() -> super::TestResult {
        let distance = [10, 0, 10, 12, 10, 12];
        let shielding = [10, 0, 10, 15, 10, 15];
        check_earned_training(661, &[43_139; 2], &distance, &shielding, 718)?;
        assert!(check_earned_training(661, &[43_200; 2], &distance, &shielding, 720).is_err());
        let unchanged = [10, 0, 10, 0, 10, 0];
        assert!(check_earned_training(661, &[43_139; 2], &unchanged, &shielding, 718).is_err());
        assert!(check_earned_training(661, &[43_139; 2], &distance, &unchanged, 718).is_err());
        Ok(())
    }

    #[test]
    fn a_neighboring_copy_cannot_supply_the_pinned_book_handle() -> super::TestResult {
        use oteryn_protocol_oteryn::world_map::{MapItem, MapTile};
        let reference = NonZeroU32::new(10).ok_or("book test reference")?;
        let handle = NonZeroU64::MIN;
        let mut entry = MapTile {
            position: ActorPosition {
                x: i32::from(BOOK_POSITION.x) + 1,
                y: i32::from(BOOK_POSITION.y),
                floor: -i16::from(BOOK_POSITION.floor),
            },
            items: vec![MapItem {
                definition: MapDefinition::Item(reference),
                origin: MapOrigin::Handle(handle),
                count: 1,
                sub_type: 0,
                appearance_id: 11_441,
            }],
            more: false,
            ground_speed: 100,
        };
        assert!(book_handle_at(std::slice::from_ref(&entry), reference).is_none());
        entry.position.x -= 1;
        require_retained_book(
            handle,
            book_handle_at(std::slice::from_ref(&entry), reference),
        )?;
        use oteryn_protocol_oteryn::world_map::MapViewHeader;
        let header = MapViewHeader {
            content_generation: [0; 32],
            bundle_digest: [0; 32],
            reset_epoch: 0,
            origin: entry.position,
            first_visible_floor: 7,
        };
        let mut neighbor = entry.clone();
        neighbor.position.x += 1;
        let before = WorldMapViewSnapshot {
            header,
            tiles: vec![entry.clone(), neighbor.clone()],
        };
        let mut delta = WorldMapViewDelta {
            header,
            tiles: vec![],
            cleared: vec![],
        };
        delta.tiles.push(neighbor.clone());
        verify_unchanged_book_map(&before, &delta)?;
        neighbor.ground_speed += 1;
        delta.tiles[0] = neighbor.clone();
        assert!(verify_unchanged_book_map(&before, &delta).is_err());
        delta.tiles.clear();
        delta.cleared.push(neighbor.position);
        assert!(verify_unchanged_book_map(&before, &delta).is_err());
        delta.cleared[0] = entry.position;
        assert!(verify_unchanged_book_map(&before, &delta).is_err());
        entry.items.clear();
        assert!(require_retained_book(handle, book_handle_at(&[entry], reference)).is_err());
        assert!(require_retained_book(handle, Some(NonZeroU64::MAX)).is_err());
        Ok(())
    }

    #[test]
    fn fresh_settlement_rejects_missing_receipt_and_each_invalid_field() {
        assert!(validate_settlement(None).is_err());
        for invalid in [
            (false, true, true),
            (true, false, true),
            (true, true, false),
        ] {
            assert!(validate_settlement(Some(invalid)).is_err());
        }
        assert!(validate_settlement(Some((true, true, true))).is_ok());
    }

    #[test]
    fn quick_relog_must_not_spend_training_pool() {
        assert!(super::matches_short_offline_pool(3_616, 60));
        assert!(!super::matches_short_offline_pool(3_616, 59));
    }

    use super::*;

    #[test]
    fn offline_status_requires_the_exact_envelope_for_each_exchange() {
        use CommandStatus::{Accepted, Rejected};
        assert!(offline_status_matches(Rejected, Rejected));
        assert!(offline_status_matches(Accepted, Accepted));
        assert!(!offline_status_matches(Accepted, Rejected));
        assert!(!offline_status_matches(Rejected, Accepted));
    }

    #[test]
    fn offline_payload_round_trips_maximum_handle() -> TestResult {
        let handle = NonZeroU64::MAX;
        let payload = offline_payload(handle);
        let decoded = oteryn_protocol_oteryn::loop_training::decode_offline_training(&payload)
            .map_err(|error| format!("decode: {error:?}"))?;
        assert_eq!(decoded, handle);
        Ok(())
    }
}
