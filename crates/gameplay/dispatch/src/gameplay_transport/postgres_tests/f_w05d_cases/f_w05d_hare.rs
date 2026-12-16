use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::ProductionKey;
use crate::durability::raid_runner::CommittedRaidAction;
use crate::durability::raid_schedule::{
    CalendarRaidCadence, CalendarRaidScheduleCandidate, RaidScheduleCandidate, RaidSchedulerCheck,
    RaidWrite,
};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, NodeId, ScopeOwnershipGeneration};
use crate::map::boot::BundleCollisionIndexExt;
use oteryn_gameplay_encounter_rules::raid::{CHECK_INTERVAL_MS, CatalogueSchedule, RaidCatalogue};
use oteryn_gameplay_entities::carrier::RaidSpawnOutcome;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;

#[test]
fn f_w05d_hare_fires_once_after_october_31_save_and_cleans_up_at_reset() -> TestResult {
    const NAME: &str = "f_w05d_hare_fires_once_after_october_31_save_and_cleans_up_at_reset";
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        eprintln!("POSTGRES_CASE_COMPLETED {NAME} route_less=true");
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async |admin| {
                let h =
                    Harness::create_with_admission_seed(admin, "w05d_hare", true, false).await?;
                let result = exercise(&h).await;
                let cleanup = h.cleanup().await;
                result?;
                cleanup
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Hare raid thread panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {NAME}");
    Ok(())
}

async fn exercise(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let world = deps.admitted.world_id;
    let channel = deps.admitted.channel_id;
    let catalogue = RaidCatalogue::embedded().map_err(debug)?;
    let key =
        ProductionKey::new("oteryn:raid.kazordoon_raids.the_halloween_hare").map_err(debug)?;
    let hare = catalogue
        .active()
        .find(|raid| raid.key == key.as_str())
        .ok_or("active Halloween Hare catalogue")?;
    let CatalogueSchedule::PostSave { window } = hare.schedule else {
        return Err("Hare must use the post-save calendar".into());
    };
    // https://tibia.fandom.com/wiki/Kazordoon_Raids#The_Halloween_Hare
    // One immediate wave of one Hare south of Dwarf Bridge on October 31.
    assert_eq!((window.start_month, window.start_day), (10, 31));
    assert_eq!((window.end_month, window.end_day), (10, 31));
    let firing = id(91);
    let position = (32624, 32018);
    let start = (position.0 - 1, position.1);
    let terrain = crate::map::spell_tiles::tests::movement_arena::rectangle(start, position, -7);
    let (controller, activated) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let room = activated.qualified_room();
    let cells = terrain
        .movement_cells(room.movement_cells())
        .map_err(debug)?;
    let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
        cells.index()
    else {
        return Err("bundle collision index".into());
    };
    let digest = index.map().overlay.base().digest();
    let selected = hare.select(digest, firing).map_err(debug)?;
    let room = room
        .bundle_view(
            cells.clone(),
            terrain.frame_binding_digest(world),
            terrain.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: i32::from(start.0),
                y: i32::from(start.1),
                floor: 7,
            },
        )
        .ok_or("Hare bundle view")?;
    let pin = ChannelContentPin::from_activation(
        world,
        1,
        active.identity().server_artifact_digest(),
        active.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (i32::from(start.0), i32::from(start.1), 7),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        channel,
        NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        2,
        pin,
    )
    .map_err(debug)?;
    native
        .install_companion_policies(&mut runtime)
        .map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    deps.combat_room = Some(room);
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    owner.reset_epoch = 1;

    sqlx::query("INSERT INTO game_world_reset_epochs
        (world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month)
        VALUES(encode($1,'hex')::uuid,1,$2,'raid-test-map',$2,$2,$2,'TIBIA_SERVER_SAVE_BERLIN_06',1,'2026-10-31 09:00:00+00','2026-10'),
              (encode($1,'hex')::uuid,2,$2,'raid-test-map',$2,$2,$2,'TIBIA_SERVER_SAVE_BERLIN_06',1,'2026-11-01 09:00:00+00','2026-11')")
        .bind(world.as_bytes().as_slice()).bind(digest.as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(world.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;

    let save: i64 = sqlx::query_scalar(
        "SELECT (extract(epoch FROM TIMESTAMPTZ '2026-10-31 09:00:00+00') * 1000)::bigint",
    )
    .fetch_one(&h.pool)
    .await?;
    let generation = ScopeOwnershipGeneration::new(1).map_err(debug)?;
    let check = |now_ms, reset_epoch, firing_id| {
        h.root.check_raid_schedules(
            &authority,
            &h.node,
            RaidSchedulerCheck {
                world,
                channel,
                generation,
                reset_epoch,
                now_ms,
                bundle_digest: digest,
                candidates: vec![RaidScheduleCandidate {
                    key: key.clone(),
                    definition: selected.definition.clone(),
                    eligible: true,
                    calendar: None,
                    firing_id,
                    global_margin_ms: 0,
                    lua: None,
                    defeat_gate: None,
                    calendar_window: Some(CalendarRaidScheduleCandidate {
                        window: window.window(),
                        cadence: CalendarRaidCadence::PostSave,
                    }),
                }],
            },
        )
    };
    assert!(check(save - 1, 1, firing).await?.firings.is_empty());
    // The World admits the post-save slot at the boundary. Its persisted
    // scheduler cadence makes the first firing due exactly one interval later.
    assert!(check(save, 1, firing).await?.firings.is_empty());
    let fired_at = save + CHECK_INTERVAL_MS;
    assert!(check(fired_at - 1, 1, firing).await?.firings.is_empty());
    assert_eq!(
        check(fired_at, 1, firing).await?.firings,
        [(firing, key.clone())]
    );
    assert!(check(fired_at + 1, 1, id(92)).await?.firings.is_empty());

    let advance = |at| {
        h.root.advance_raid_run(
            &h.node,
            firing,
            channel,
            generation,
            selected.definition.clone(),
            at,
        )
    };
    let notice = advance(fired_at).await?.ok_or("Hare announcement")?;
    assert_eq!(
        notice.action,
        CommittedRaidAction::Announcement {
            text: "Beware, beware the halloween hare.".into(),
            advance: true,
        }
    );
    owner
        .broadcast_raid_notice(&notice)
        .await
        .map_err(|()| "visible Hare announcement")?;
    assert_eq!(
        h.root
            .acknowledge_raid_effect(&h.node, notice.identity, Vec::new(), fired_at)
            .await?,
        RaidWrite::Applied,
    );
    let wave = advance(fired_at)
        .await?
        .ok_or("Hare wave at first due check")?;
    assert!(matches!(
        wave.action,
        CommittedRaidAction::Wave {
            inserted: 1,
            boss_step: true,
            ..
        }
    ));
    let placed = owner
        .apply_raid_wave(&wave, &selected, digest)
        .await
        .map_err(|()| "physical Hare wave")?
        .ok_or("Hare wave placement")?;
    assert_eq!(placed.len(), 1);
    assert!(placed[0].placed);
    assert_eq!(
        h.root
            .acknowledge_raid_effect(&h.node, wave.identity, placed, fired_at)
            .await?,
        RaidWrite::Applied,
    );
    let count = sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM game_world_raid_creature_placements WHERE placed",
    );
    assert_eq!(count.fetch_one(&h.pool).await?, 1);
    {
        let runtime = deps.runtime.lock().await;
        let live = runtime.raid_creatures(firing).map_err(debug)?;
        let [hare] = live.as_slice() else {
            return Err("exactly one Hare actor".into());
        };
        assert!(hare.alive);
        assert!(!hare.boss);
        let RaidSpawnOutcome::Placed(actor) = hare.outcome else {
            return Err("placed Hare actor".into());
        };
        let at = runtime
            .read_actor_position(actor)
            .map_err(debug)?
            .position();
        assert_eq!(
            (at.x, at.y, at.floor),
            (i32::from(position.0), i32::from(position.1), 7)
        );
        assert_eq!(
            runtime
                .companion_snapshot(actor)
                .map_err(debug)?
                .state
                .policy
                .definition_key,
            "oteryn:creature.the_halloween_hare",
        );
    }

    // Advance the reset fact. The ordinary scheduler/runner must retire this
    // firing and the channel must release its durable placement.
    sqlx::query(
        "UPDATE game_world_reset_active SET reset_epoch=2 WHERE world_id=encode($1,'hex')::uuid",
    )
    .bind(world.as_bytes().as_slice())
    .execute(&h.pool)
    .await?;
    let next_save = save + 86_400_000;
    assert!(check(next_save, 2, id(93)).await?.firings.is_empty());
    let cleanup = advance(next_save).await?.ok_or("Hare reset cleanup")?;
    assert_eq!(cleanup.action, CommittedRaidAction::Lost);
    {
        let mut runtime = deps.runtime.lock().await;
        let stamp = runtime.issue_owner_work().map_err(debug)?;
        assert_eq!(
            runtime
                .finish_raid_run(stamp, firing, true)
                .map_err(debug)?,
            1
        );
        assert!(
            runtime
                .raid_creatures(firing)
                .map_err(debug)?
                .iter()
                .all(|status| !status.alive)
        );
    }
    assert_eq!(
        h.root
            .acknowledge_raid_effect(&h.node, cleanup.identity, Vec::new(), next_save)
            .await?,
        RaidWrite::Applied,
    );
    assert!(advance(next_save).await?.is_none());
    let retired: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_world_raid_creatures WHERE state=2")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(retired, 1);
    Ok(())
}
