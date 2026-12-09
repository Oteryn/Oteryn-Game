use super::death_ml_loss_composed_fixtures::production_generation_with_pin;
use super::e2e_eqp_wire::{
    Replay, disconnected, publish_loss, read_snapshot_body, send_command, signed_successor,
};
use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::{RecoverySource, resume_same_session};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
};
use oteryn_protocol_oteryn::cyclopedia_tracker::{
    COMMAND_TYPE_BESTIARY_TRACKER as COMMAND, COMMAND_TYPE_BOSSTIARY_TRACKER as BOSS_COMMAND,
    TrackerAction, TrackerRequest, TrackerSnapshot, decode_domain_snapshot, decode_snapshot,
    encode_request,
};
use std::time::Duration;

const RAT: &str = "oteryn:creature.rat";
const CAPS: &[u32] = &[4, 6, 12, 14, 39, 179, 197];

#[test]
fn f_p22c_reconnect_replays_unread_add_reply_and_fences_the_old_writer() -> TestResult {
    run_case(
        "f_p22c_reconnect_replays_unread_add_reply_and_fences_the_old_writer",
        replay_unread_add,
    )
}

#[test]
fn f_p22c_relogin_loads_sorted_membership_with_independent_tracker_caps() -> TestResult {
    run_case(
        "f_p22c_relogin_loads_sorted_membership_with_independent_tracker_caps",
        relogin_with_full_bestiary,
    )
}

fn run_case(
    name: &'static str,
    check: impl for<'a> AsyncFnOnce(
        &'a Harness,
        &'a ComposedFreshAdmission<'a, 'a, 'a>,
        AdmittedSession,
    ) -> TestResult
    + Send
    + 'static,
) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| scenario(admin, check).await).map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "tracker reconnect scenario panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn scenario(
    admin: String,
    check: impl for<'a> AsyncFnOnce(
        &'a Harness,
        &'a ComposedFreshAdmission<'a, 'a, 'a>,
        AdmittedSession,
    ) -> TestResult,
) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, "p22c_reconnect", true, false).await?;
    prepare_current_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = {
        let _boot = h.root.boot_pass_deadline(Duration::from_secs(15));
        h.root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?
    };
    let recovery = RecoverySource::start(&h).await?;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = production_generation_with_pin(world, "content-1")?;
    let active = controller.active().ok_or("active tracker content")?;
    let frame = pin.frame_binding().digest();
    let room = pin.qualified_room().clone();
    let deps = Dependencies::with_content(
        pin.into_channel_pin(),
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = Some(active);
    owner.evidence = &recovery.evidence;
    deps.initialize(&owner).await;
    let mut admitted = deps.admitted;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(admitted.game_session_id)
        .await?
        .0;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                deps.actor,
                admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
    }
    admitted.item_fence =
        Some(crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, CAPS)
            .ok_or("tracker reconnect capabilities")?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(active.identity().server_artifact_digest().as_slice())
        .bind(active.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;

    check(&h, &owner, admitted).await?;
    drop(owner);
    drop(recovery);
    drop(authority);
    drop(seal);
    h.cleanup().await
}

async fn replay_unread_add(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let payload = encode_request(&change(TrackerAction::Add)).ok_or("add request")?;
    let ordinal = admitted.continuity.next_command_id;
    let generation = admitted.continuity.connection_generation;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        disconnected(
            serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await,
            "tracker original",
        )
    };
    let driving = async {
        read_snapshot_body(&mut client, generation).await?;
        send_command(&mut client, generation, ordinal, COMMAND, &payload).await?;
        while membership(h).await?.is_empty() {
            tokio::task::yield_now().await;
        }
        // Close the socket with the result unread, after PostgreSQL exposes the commit.
        drop(client);
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (lost, ()) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::try_join!(serving, driving)
    })
    .await??;
    assert_eq!(membership(h).await?, [RAT]);

    publish_loss(owner, lost).await?;
    let token = RecoverySource::token(72)?;
    let original = Replay {
        ordinal,
        kind: COMMAND,
        payload: &payload,
        target: None,
    };
    // The client cannot acknowledge a sequence from the discarded reply.
    let mut client_view = lost;
    client_view.continuity.server_sequence = admitted.continuity.server_sequence;
    let (resumed, _, replay) =
        signed_successor(&h.pool, owner, client_view, (72, &token), &original).await?;
    assert_eq!(resumed.continuity.connection_generation, generation + 1);
    let reply = decode_snapshot(&replay).ok_or("tracker replay reply")?;
    let current = owner
        .cyclopedia_tracker(resumed, COMMAND, TrackerRequest::Read)
        .await
        .ok_or("current tracker reply")?;
    assert_eq!(reply, current);
    assert_eq!(reply.entries.len(), 1);
    assert_eq!(reply.entries[0].creature_key, RAT);
    assert_eq!(reply.entries[0].kill_count, 0);
    assert!(
        owner
            .cyclopedia_tracker(lost, COMMAND, change(TrackerAction::Remove))
            .await
            .is_none()
    );
    assert_eq!(membership(h).await?, [RAT]);

    Ok(())
}

fn change(action: TrackerAction) -> TrackerRequest {
    TrackerRequest::Change {
        action,
        creature_key: RAT.into(),
    }
}

async fn membership(h: &Harness) -> TestResult<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT creature_key FROM game_character_cyclopedia_tracker ORDER BY creature_key",
    )
    .fetch_all(&h.pool)
    .await?)
}

async fn relogin_with_full_bestiary(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    // Crystal 201189f8 keeps independent sets (src/creatures/players/player.cpp:820-858)
    // and saves each set (src/io/functions/iologindata_save_player.cpp:523-528,1010-1018).
    // Oteryn loads those memberships in canonical-key order.
    // https://tibia.fandom.com/wiki/Cyclopedia#Bestiary (revision 1150704) gives the 50-entry cap.
    let cap = 50;
    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("tracker catalogue")?;
    let rewards = owner.reward_table();
    let candidates = native
        .creature_profiles()
        .records
        .iter()
        .map(|record| record.profile.target.key.as_str());
    let mut races: Vec<_> = candidates
        .clone()
        .filter(|key| {
            rewards.row(key).is_ok_and(|row| {
                row.race
                    .as_ref()
                    .is_some_and(|race| race.kill_thresholds().len() == 3)
            })
        })
        .take(cap + 1)
        .collect();
    races.sort_unstable();
    assert_eq!(races.len(), cap + 1);
    let (overflow, tracked) = races.split_first().ok_or("overflow race")?;
    let mut bosses: Vec<_> = candidates
        .filter(|key| rewards.boss(key).is_some())
        .take(cap + 2)
        .collect();
    bosses.sort_unstable();
    assert_eq!(bosses.len(), cap + 2);
    let (removed_boss, expected_bosses) = bosses.split_first().ok_or("tracked bosses")?;
    sqlx::query(
        "INSERT INTO game_character_bosstiary_progress(character_id,boss_key,kill_count)
         SELECT encode($1,'hex')::uuid, key, 1 FROM unnest($2::text[]) AS keys(key)",
    )
    .bind(id(41).as_slice())
    .bind(&bosses)
    .execute(&h.pool)
    .await?;

    for key in tracked.iter().rev() {
        update(owner, admitted, COMMAND, TrackerAction::Add, key)
            .await
            .ok_or("Bestiary add")?;
    }
    for key in expected_bosses.iter().chain([removed_boss]) {
        update(owner, admitted, BOSS_COMMAND, TrackerAction::Add, key)
            .await
            .ok_or("Bosstiary add with a full Bestiary")?;
    }
    assert!(
        update(owner, admitted, COMMAND, TrackerAction::Add, overflow)
            .await
            .is_none()
    );
    assert_eq!(
        update(
            owner,
            admitted,
            BOSS_COMMAND,
            TrackerAction::Remove,
            removed_boss
        )
        .await
        .ok_or("boss removal")?
        .entries
        .len(),
        cap + 1,
    );
    let (removed_race, expected_races) = tracked.split_last().ok_or("tracked races")?;
    assert_eq!(
        update(
            owner,
            admitted,
            COMMAND,
            TrackerAction::Remove,
            removed_race
        )
        .await
        .ok_or("race removal")?
        .entries
        .len(),
        cap - 1,
    );

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        disconnected(
            serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await,
            "tracker original",
        )
    };
    let driving = async {
        read_snapshot_body(&mut client, admitted.continuity.connection_generation).await?;
        drop(client);
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (lost, ()) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::try_join!(serving, driving)
    })
    .await??;
    publish_loss(owner, lost).await?;
    let resumed = resume_same_session(
        owner,
        lost.game_session_id,
        &RecoverySource::token(73)?,
        73,
        CAPS,
    )
    .await?;
    assert_eq!(resumed.continuity.connection_generation, 2);
    let snapshot = owner
        .cyclopedia_tracker_snapshot(resumed)
        .await
        .ok_or("relogin join snapshot")?;
    let (bestiary, bosstiary) = decode_domain_snapshot(&snapshot).ok_or("tracker domain")?;
    assert_eq!(
        rows(&bestiary),
        expected_races
            .iter()
            .map(|key| (*key, 0))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        rows(&bosstiary),
        expected_bosses
            .iter()
            .map(|key| (*key, 1))
            .collect::<Vec<_>>(),
    );
    let replaced = update(owner, resumed, COMMAND, TrackerAction::Add, overflow)
        .await
        .ok_or("reused Bestiary slot after relogin")?;
    assert_eq!(
        rows(&replaced),
        races[..cap].iter().map(|key| (*key, 0)).collect::<Vec<_>>()
    );
    Ok(())
}

async fn update(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command: u32,
    action: TrackerAction,
    key: &str,
) -> Option<TrackerSnapshot> {
    owner
        .cyclopedia_tracker(
            admitted,
            command,
            TrackerRequest::Change {
                action,
                creature_key: key.into(),
            },
        )
        .await
}

fn rows(snapshot: &TrackerSnapshot) -> Vec<(&str, u32)> {
    snapshot
        .entries
        .iter()
        .map(|entry| (entry.creature_key.as_str(), entry.kill_count))
        .collect()
}
