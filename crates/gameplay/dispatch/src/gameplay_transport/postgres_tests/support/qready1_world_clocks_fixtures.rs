use oteryn_gameplay_world::map::view::MapFacts;
use super::fixture::Harness;

use super::{AdmittedSession, ComposedFreshAdmission, TestResult};

use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position};

use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

struct PeriodWake {
    world_ms: u64,
    stop: oteryn_foundation::CancellationToken,
}

impl crate::foundation::owner_timer::OwnerClock for PeriodWake {
    fn now(&self) -> crate::foundation::owner_timer::SemanticTimeMicros {
        crate::foundation::owner_timer::SemanticTimeMicros::from_micros(0)
    }
}

impl crate::gameplay_transport::world_respawns::RespawnWake for PeriodWake {
    fn world_clock_utc_ms(&self) -> Option<u64> {
        Some(self.world_ms)
    }

    async fn sleep_until(&self, _: crate::foundation::owner_timer::SemanticTimeMicros) {
        self.stop.cancel();
    }
}

async fn world_period(owner: &ComposedFreshAdmission<'_, '_, '_>, minute: u64) -> TestResult {
    let stop = oteryn_foundation::CancellationToken::new();
    let wake = PeriodWake {
        world_ms: minute * crate::world_clock::TIBIAN_MINUTE_MS,
        stop: stop.clone(),
    };
    assert_eq!(
        crate::gameplay_transport::world_respawns::drive(
            &owner.runtime,
            &wake,
            &stop,
            |_, _| Ok(()),
            owner.bundle_map(),
            None,
        )
        .await,
        crate::monster_owner_cycle::respawn_job::RespawnExit::Shutdown
    );
    Ok(())
}

async fn use_command(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    target: &WorldObjectTarget,
    id: u64,
) -> TestResult<UseDisposition> {
    // The wire helper respects the real 200 ms action cooldown and retains replay state.
    super::quest_callbacks_fixtures::wire_use_targets_retained(owner, admitted, &[(id, target)])
        .await?
        .first()
        .map(|(_, disposition)| *disposition)
        .ok_or_else(|| "USE response".into())
}

async fn snapshot(h: &Harness, callback: &Callback) -> TestResult<(i64, i64, i64, i64)> {
    Ok(sqlx::query_as("SELECT coalesce((SELECT value FROM game_character_quest_tracks WHERE track_key=$1),-1),(SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$2),(SELECT count(*) FROM game_reward_claim_mint_receipts),(SELECT coalesce(sum(quantity),0)::bigint FROM game_quest_callback_consumptions WHERE transition_key=$2)")
        .bind(&callback.state_ops[0].track).bind(&callback.key).fetch_one(&h.pool).await?)
}

async fn reset_chest_world(owner: &mut ComposedFreshAdmission<'_, '_, '_>, h: &Harness) -> TestResult {
    let epoch = i64::try_from(owner.reset_epoch + 1)?;
    let world = owner.world_id;
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month)
        VALUES(encode($1,'hex')::uuid,$2::bigint,$3,'map-1',$3,$3,$3,'TIBIA_SERVER_SAVE_BERLIN_06',1,statement_timestamp(),to_char(game_server_save_day(statement_timestamp()),'YYYY-MM'))")
        .bind(world.as_bytes().as_slice()).bind(epoch).bind([1_u8;32].as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,$2::bigint)
        ON CONFLICT(world_id) DO UPDATE SET reset_epoch=EXCLUDED.reset_epoch")
        .bind(world.as_bytes().as_slice()).bind(epoch).execute(&h.pool).await?;
    owner.reset_epoch = u64::try_from(epoch)?;
    Ok(())
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    callback: &Callback,
) -> TestResult {
    let captain = callback.key == "oteryn:quest-callback/captain-iglues-left-chest";
    let raven = callback
        .key
        .ends_with("/qready1-threatened-raven-herb");
    // 2023-11-15 05:59:59 in the Berlin server-save calendar.
    let epoch = if captain { 1_700_024_399 } else { 1_700_000_000 };
    h.root.set_test_quest_clock(epoch)?;
    let wait = match callback.state_ops[0].from {
        oteryn_gameplay_quests::quest::reward_callbacks::StateCondition::ElapsedAtLeast {
            seconds,
        } => i64::from(seconds),
        _ => return Err("production clock predicate".into()),
    };
    if captain {
        assert_eq!(wait, 86_400);
    }
    let mint_lines = i64::from(callback.effects.item_reward.is_some());
    let position = callback.selector.position.ok_or("source position")?;
    use oteryn_gameplay_world::world_clock::{WorldClockSource, SUNRISE_START, TIBIAN_MINUTE_MS};
    let map = owner.bundle_map().ok_or("map")?;
    let light_period = oteryn_gameplay_quests::quest::world_callbacks::light_period::owns(callback);
    let tile = crate::gameplay_transport::quest_callbacks::tile(position);
    let key = if raven {
        world_period(owner, 1_080).await?;
        assert!(map.facts.movement_items(tile).is_empty());
        world_period(owner, 1_170).await?;
        world_period(owner, 1_171).await?;
        let entries = map.facts.movement_items(tile);
        assert_eq!(entries.len(), 1, "the World tick publishes exactly one bush");
        let [entry] = entries.as_slice() else {
            return Err("night bush".into());
        };
        assert_eq!(entry.facts.appearance_id, 25783);
        assert!(entry.facts.bound);
        let crate::map::view::EntrySource::Added(id) = entry.source else {
            return Err("clock-owned bush".into());
        };
        id.get()
    } else if light_period {
        oteryn_gameplay_items::event_planting::world_change_item_key(
            callback.selector.appearance.ok_or("source appearance")?,
            position.x, position.y, u8::try_from(-i16::from(position.floor))?,
        )
        .ok_or("source key")?
    } else {
        oteryn_world_bundle::bundle::placement_key(position.floor, position.x, position.y, 1)
            .ok_or("source key")?
    };
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let mut target = WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    };
    let fence = admitted.item_fence.ok_or("item fence")?;
    // Start the Captain case one second before a different collector's stock renews.
    // This character has no quest receipt and would pass a personal clock alone.
    if captain {
        let direct_write: bool = sqlx::query_scalar(
            "SELECT has_table_privilege('oteryn_game_runtime','game_captain_iglue_chest_stock','INSERT,UPDATE,DELETE,TRUNCATE')",
        ).fetch_one(&h.pool).await?;
        assert!(!direct_write);
        sqlx::query("INSERT INTO game_captain_iglue_chest_stock(world_id, channel_id, collected_at) VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid, $3)")
            .bind(admitted.world_id.as_bytes().as_slice())
            .bind(admitted.channel_id.as_bytes().as_slice())
            .bind(epoch - 1)
            .execute(&h.pool)
            .await?;
        assert_eq!(use_command(owner, admitted, &target, 1).await?, UseDisposition::Rejected);
        assert_eq!(snapshot(h, callback).await?, (-1, 0, 0, 0));
        h.root.advance_test_quest_clock(1)?;
        assert_eq!(use_command(owner, admitted, &target, 2).await?, UseDisposition::Rejected);
        assert_eq!(snapshot(h, callback).await?, (-1, 0, 0, 0));
        reset_chest_world(owner, h).await?;
    }
    let epoch = epoch + i64::from(captain);
    let clock_before_use: i64 = sqlx::query_scalar("SELECT floor(extract(epoch FROM now()))::bigint")
        .fetch_one(&h.pool).await?;
    // The night source is first used after sunrise as command 1. Repeating that command
    // replays its retained result (session_ingress::reserve), so the harvest is command 2.
    let first_use = if captain { 3 } else if callback.offerings.is_empty() && !light_period { 1 } else { 2 };
    if !callback.offerings.is_empty() {
        assert_eq!(
            use_command(owner, admitted, &target, 1).await?,
            UseDisposition::Rejected
        );
        assert_eq!(snapshot(h, callback).await?, (-1, 0, 0, 0));
        for (i, input) in callback.offerings.iter().enumerate() {
            super::quest_world_callbacks_fixtures::input_item(owner, fence, input, 101 + i as u64, false)
                .await?;
        }
    }
    if light_period {
        // Re-borrow the map after the Captain branch resets the chest world.
        let map = owner.bundle_map().ok_or("map")?;
        let clock = WorldClockSource::new(0);
        let tick = |minute| {
            clock.project_light_period(map.overlay.base(), &map.facts, u64::from(minute) * TIBIAN_MINUTE_MS)
        };
        tick(0)?;
        assert!(map.facts.movement_item(key).is_some());
        target.expected_revision = map.facts.object_revision(key);
        tick(SUNRISE_START)?;
        assert!(map.facts.movement_item(key).is_none());
        // A current revision that names no entry has nothing to use (world_map::resolve_map_target).
        assert_eq!(use_command(owner, admitted, &target, 1).await?, UseDisposition::NothingToUse);
        assert_eq!(snapshot(h, callback).await?, (-1, 0, 0, 0));
        tick(oteryn_protocol_oteryn::world_clock::TIBIAN_MINUTES_PER_DAY)?;
        assert!(map.facts.movement_item(key).is_some());
        target.expected_revision = map.facts.object_revision(key);
    }
    assert_eq!(
        use_command(owner, admitted, &target, first_use).await?,
        UseDisposition::Committed
    );
    let first_target = target.clone();
    target.expected_revision = owner.bundle_map().ok_or("map")?.facts.object_revision(key);
    if captain {
        let available: (bool, bool) = sqlx::query_as("SELECT letter_available,salmon_available FROM game_captain_iglue_chest_stock")
            .fetch_one(&h.pool).await?;
        assert_eq!(available, (false, true));
        assert_eq!(use_command(owner, admitted, &target, 4).await?, UseDisposition::Committed);
        target.expected_revision = owner.bundle_map().ok_or("map")?.facts.object_revision(key);
    }
    let claims = 1 + i64::from(captain);
    let before = snapshot(h, callback).await?;
    assert_eq!(
        before,
        (
            epoch,
            claims,
            mint_lines * claims,
            if callback.offerings.is_empty() { 0 } else { 6 }
        )
    );
    assert_eq!(
        use_command(owner, admitted, &target, first_use + 1 + u64::from(captain)).await?,
        UseDisposition::Rejected
    );
    assert_eq!(snapshot(h, callback).await?, before);
    h.root.advance_test_quest_clock(wait - 1)?;
    assert_eq!(
        use_command(owner, admitted, &target, first_use + 2 + u64::from(captain)).await?,
        UseDisposition::Rejected
    );
    assert_eq!(snapshot(h, callback).await?, before);
    h.root.advance_test_quest_clock(1)?;
    if captain { reset_chest_world(owner, h).await?; }
    for (i, input) in callback.offerings.iter().enumerate() {
        super::quest_world_callbacks_fixtures::input_item(owner, fence, input, 201 + i as u64, false)
            .await?;
    }
    assert_eq!(
        use_command(owner, admitted, &target, first_use + 3 + u64::from(captain)).await?,
        UseDisposition::Committed
    );
    if captain {
        target.expected_revision = owner.bundle_map().ok_or("map")?.facts.object_revision(key);
        assert_eq!(use_command(owner, admitted, &target, 8).await?, UseDisposition::Committed);
    }
    let after = snapshot(h, callback).await?;
    if raven {
        let map = owner.bundle_map().ok_or("map")?;
        target.expected_revision = map.facts.object_revision(key);
        world_period(owner, 1_800).await?;
        assert!(map.facts.movement_items(tile).is_empty(), "sunrise removes the bush");
        assert_eq!(
            use_command(owner, admitted, &target, first_use + 4).await?,
            UseDisposition::NothingToUse
        );
        world_period(owner, 2_610).await?;
        assert_eq!(map.facts.movement_items(tile).len(), 1);
        assert_ne!(map.facts.object_revision(key), first_target.expected_revision);
        assert_eq!(
            use_command(owner, admitted, &first_target, first_use + 5).await?,
            UseDisposition::Rejected
        );
        assert_eq!(snapshot(h, callback).await?, after);
    }
    assert_eq!(
        after,
        (
            epoch + wait,
            claims * 2,
            mint_lines * claims * 2,
            if callback.offerings.is_empty() { 0 } else { 12 }
        )
    );
    if captain {
        let collected_at: i64 = sqlx::query_scalar(
            "SELECT collected_at FROM game_captain_iglue_chest_stock
             WHERE world_id = encode($1,'hex')::uuid AND channel_id = encode($2,'hex')::uuid",
        )
        .bind(admitted.world_id.as_bytes().as_slice())
        .bind(admitted.channel_id.as_bytes().as_slice())
        .fetch_one(&h.pool)
        .await?;
        let db_now: i64 = sqlx::query_scalar("SELECT floor(extract(epoch FROM now()))::bigint")
            .fetch_one(&h.pool).await?;
        assert!((clock_before_use..=db_now).contains(&collected_at));
        let rewards: Vec<(String, i64)> = sqlx::query_as(
            "SELECT i.definition_production_key,sum(i.quantity)::bigint
             FROM game_item_instances i JOIN game_item_container_entries e USING(item_instance_id)
             WHERE i.lifecycle=1 AND i.definition_production_key IN ('oteryn:item.tibia.i3506','oteryn:item.tibia.i3579')
             GROUP BY 1 ORDER BY 1",
        ).fetch_all(&h.pool).await?;
        assert_eq!(rewards, vec![("oteryn:item.tibia.i3506".into(), 2), ("oteryn:item.tibia.i3579".into(), 24)]);
        let texts: Vec<String> = sqlx::query_scalar(
            "SELECT t.text FROM game_item_texts t JOIN game_item_instances i USING(item_instance_id) WHERE i.definition_production_key='oteryn:item.tibia.i3506'",
        ).fetch_all(&h.pool).await?;
        assert_eq!(texts, ["Treasure of Captain Iglue"; 2]);
    } else if callback.effects.item_reward.is_some() {
        let reward:(String,i64)=sqlx::query_as("SELECT min(i.definition_production_key),sum(m.quantity)::bigint FROM game_reward_claim_mint_receipts m JOIN game_item_instances i USING(item_instance_id)").fetch_one(&h.pool).await?;
        assert_eq!(reward, ("oteryn:item.tibia.i5953".into(), 2));
    }
    if captain {
        // Arrange the already collected stock in channel A. The same character
        // enters channel B with the personal stamp and prior mint still intact.
        let moved = sqlx::query("UPDATE game_captain_iglue_chest_stock SET channel_id=uuidv7()
            WHERE channel_id=encode($1,'hex')::uuid")
            .bind(admitted.channel_id.as_bytes().as_slice()).execute(&h.pool).await?;
        assert_eq!(moved.rows_affected(), 1);
        target.expected_revision = owner.bundle_map().ok_or("map")?.facts.object_revision(key);
        assert_eq!(use_command(owner, admitted, &target, 9).await?, UseDisposition::Committed);
        target.expected_revision = owner.bundle_map().ok_or("map")?.facts.object_revision(key);
        assert_eq!(use_command(owner, admitted, &target, 10).await?, UseDisposition::Committed);
        assert_eq!(snapshot(h, callback).await?, (epoch + wait, 6, 6, 0));
        let empty: i64 = sqlx::query_scalar("SELECT count(*) FROM game_captain_iglue_chest_stock WHERE collected_at>0 AND NOT letter_available AND NOT salmon_available")
            .fetch_one(&h.pool).await?;
        assert_eq!(empty, 2);
        target.expected_revision = owner.bundle_map().ok_or("map")?.facts.object_revision(key);
        assert_eq!(use_command(owner, admitted, &target, 11).await?, UseDisposition::Rejected);
    }
    let before_replay = if captain { (epoch + wait, 6, 6, 0) } else { after };
    assert_eq!(snapshot(h, callback).await?, before_replay);
    // A new transport retains its sequence, not its retired response cache.
    // SQL replay after reconnect is covered by qready1_world_clock_rewards.
    let replay = use_command(owner, admitted, &first_target, first_use).await;
    assert!(
        replay
            .as_ref()
            .err()
            .is_some_and(|error| error.to_string().contains("CommandOutcomeExpired")),
        "expired historical wire command must close the transport"
    );
    assert_eq!(
        snapshot(h, callback).await?,
        before_replay,
        "historical wire replay cannot mint or consume twice"
    );
    Ok(())
}

pub(super) async fn bewitched(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    callback: &Callback,
) -> TestResult {
    use crate::gameplay_transport::connection::FreshAdmissionAuthority;
    use oteryn_gameplay_quests::quest::{bewitched::{FAVOUR, FIREWOOD}, reward_callbacks::StateMutation};
    // The ingredient USE names a carried item and a map object; its session negotiates both.
    let mut capabilities = admitted.continuity.selected_capabilities.as_slice().to_vec();
    capabilities.extend([3, 4, 6, 11, 15, 18]);
    capabilities.sort_unstable();
    capabilities.dedup();
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(owner.offered_capabilities(), &capabilities)
            .ok_or("Bewitched item use capabilities")?;
    let rule = oteryn_gameplay_world_change::rounds::bewitched()?;
    let starts_at: i64 = sqlx::query_scalar(
        "SELECT extract(epoch FROM (make_date(2026,$1,$2)+time '10:00') AT TIME ZONE 'Europe/Berlin')::bigint",
    ).bind(rule.start_month).bind(rule.start_day).fetch_one(&h.pool).await?;
    let position = callback.selector.position.ok_or("cauldron")?;
    let input = callback.item_on_target.as_ref().ok_or("ingredient")?;
    let item: u16 = input.item.rsplit_once(".i").ok_or("item identity")?.1.parse()?;
    let StateMutation::Add { value: favour } = callback.state_ops.first().ok_or("Favor")?.effect else {
        return Err("Favor credit missing".into());
    };
    let quantity = || async {
        sqlx::query_scalar::<_, i32>("SELECT quantity FROM game_world_event_rounds WHERE event_key=$1 AND starts_at=$2 AND round_index=0")
            .bind(&rule.key).bind(starts_at).fetch_one(&h.pool).await
    };
    let balance = || async {
        sqlx::query_scalar::<_, i64>("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(FAVOUR).fetch_one(&h.pool).await
    };
    h.root.set_test_quest_clock(starts_at - 1)?;
    super::qengine_voucher_stories_fixtures::mint(owner, admitted, item, 3, &mut 811).await?;
    let use_tool = super::tibia_tales_fixtures::use_tool_at;
    assert_eq!(use_tool(owner, admitted, position, 1, u32::from(item)).await?, UseDisposition::Rejected);
    assert_eq!(super::qengine_voucher_stories_fixtures::quantity(h, item).await?, 3);

    // One more ingredient remains after prior World contributions.
    sqlx::query("INSERT INTO game_world_event_rounds VALUES(encode($1,'hex')::uuid,$2,$3,0,$4)")
        .bind(owner.world_id.as_bytes().as_slice()).bind(&rule.key).bind(starts_at).bind(rule.goal - 1)
        .execute(&h.pool).await?;
    h.root.advance_test_quest_clock(1)?;
    assert_eq!(use_tool(owner, admitted, position, 1, u32::from(item)).await?, UseDisposition::Committed);
    assert_eq!(quantity().await?, rule.goal);
    assert_eq!(balance().await?, favour);
    assert_eq!(use_tool(owner, admitted, position, 1, u32::from(item)).await?, UseDisposition::Rejected);
    let wood = FIREWOOD.rsplit_once(".i").ok_or("firewood ID")?.1.parse::<u16>()?;
    let mut ordinal = 812;
    super::qengine_voucher_stories_fixtures::mint(owner, admitted, wood, 1, &mut ordinal).await?;
    assert_eq!(use_tool(owner, admitted, position, 1, u32::from(wood)).await?, UseDisposition::Committed);
    assert_eq!(quantity().await?, rule.goal);
    assert_eq!(balance().await?, favour + 1);
    h.root.advance_test_quest_clock(rule.round_seconds)?;
    assert_eq!(use_tool(owner, admitted, position, 1, u32::from(item)).await?, UseDisposition::Rejected);
    assert_eq!(super::qengine_voucher_stories_fixtures::quantity(h, item).await?, 2);

    let [npc] = super::classic_quests_fixtures::install(owner, admitted, ["oteryn:npc.minzy"]).await?;
    let _ = super::classic_quests_fixtures::talk(owner, admitted, npc, 39700, "hi").await?;
    let reward = oteryn_gameplay_quests::quest::reward_callbacks::load()?
        .into_iter().find(|reward| reward.npc == "oteryn:npc.minzy"
            && reward.keywords.iter().any(|word| word == "mana potion"))
        .ok_or("Minzy's Favor exchange")?;
    let potion = reward.give.as_ref().ok_or("potion")?.item.rsplit_once(".i").ok_or("potion ID")?.1.parse()?;
    let before = super::qengine_voucher_stories_fixtures::quantity(h, potion).await?;
    assert_eq!(
        super::classic_quests_fixtures::talk(owner, admitted, npc, 39701, "mana potion").await?,
        reward.reply,
    );
    assert_eq!(balance().await?, 1);
    assert_eq!(super::qengine_voucher_stories_fixtures::quantity(h, potion).await?, before + 1);
    // A refused NPC exchange still speaks its failure lines under the Rejected disposition.
    assert_eq!(
        super::classic_quests_fixtures::talk_expecting(
            owner,
            admitted,
            npc,
            39702,
            "mana potion",
            oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::Rejected,
        )
        .await?,
        reward.failure_reply,
    );
    Ok(())
}

pub(super) async fn legacy_bewitched(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    callback: &Callback,
) -> TestResult {
    let fence = admitted.item_fence.ok_or("item fence")?;
    for (ordinal, input) in callback.offerings.iter().enumerate() {
        super::quest_world_callbacks_fixtures::input_item(owner, fence, input, 101 + ordinal as u64, false)
            .await?;
    }
    let position = callback.selector.position.ok_or("historical cauldron")?;
    let key = oteryn_world_bundle::bundle::placement_key(position.floor, position.x, position.y, 1)
        .ok_or("historical cauldron placement")?;
    let map = owner.bundle_map().ok_or("map")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let target = WorldObjectTarget { placement, expected_revision: map.facts.object_revision(key) };
    let before = snapshot(h, callback).await?;
    assert_ne!(use_command(owner, admitted, &target, 1).await?, UseDisposition::Committed);
    assert_eq!(snapshot(h, callback).await?, before);
    Ok(())
}

pub(super) const COMPLETE_BEWITCHED: &str = "qready1-bewitched-full";
const WITCH_CELLAR: Position = Position {
    x: 32734,
    y: 31935,
    floor: -12,
};
const BREW_STAIRS: Position = Position {
    x: 32770,
    y: 32026,
    floor: -8,
};
const DEFENSE_APPROACH: Position = Position {
    x: 32731,
    y: 31936,
    floor: -12,
};
const DEFENSE_ENTRY: Position = Position {
    y: 31937,
    ..DEFENSE_APPROACH
};
const REPORT_CAULDRON: Position = Position {
    x: 32732,
    y: 31935,
    floor: -12,
};

pub(super) fn bewitched_start() -> Position {
    WITCH_CELLAR
}

pub(super) fn bewitched_world(
    native: &crate::content::native_gameplay::NativeGameplayState,
    contribution: &Callback,
) -> TestResult<crate::map::boot::BundleWorld> {
    let site = contribution.selector.position.ok_or("cauldron position")?;
    super::qc_pinned_world::crop(
        native,
        WITCH_CELLAR,
        &[site, DEFENSE_ENTRY, REPORT_CAULDRON],
    )
}

pub(super) async fn bewitched_exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    contribution: &Callback,
) -> TestResult {
    // Every `?` below names itself, so a bare durability error says where it rose.
    fn at<E: std::fmt::Display>(step: &'static str) -> impl FnOnce(E) -> String {
        move |error| format!("{step}: {error}")
    }
    use super::fixture::debug;
    use super::m39_bone_journey_fixtures::stage;
    use super::quest_world_callbacks_fixtures::native_journal_description_and_resume;
    use super::questpc8_authored_programmes_fixtures::{object_target, use_target};
    use super::questpc8_mystery_geometry_fixtures::arrive;
    use crate::gameplay_transport::connection::FreshAdmissionAuthority;
    use crate::map::overlay::TilePos;
    use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;

    const SURVEY: &str = "oteryn:quest-progress/authored/bewitched/s1";
    const DEFENSE: &str = "oteryn:quest-progress/authored/bewitched/defense";
    const COUNT: &str = "oteryn:quest-progress/authored/bewitched/bane-bringer";
    const BANE_BRINGER: &str = "oteryn:creature.bane_bringer";
    let tile = |pos: Position| TilePos {
        x: pos.x,
        y: pos.y,
        floor: pos.floor,
    };
    let session = admitted.game_session_id;
    let actor = admitted.runtime_actor.ok_or("Bewitched player")?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "quest fence").map_err(at("bewitched step 1"))?
        .ok_or("quest fence")?;
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    {
        let mut runtime = owner.runtime.lock().await;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug).map_err(at("bewitched step 2"))?;
        runtime
            .bind_attacker_lease(
                actor,
                session,
                crate::foundation::CharacterLease::new(
                    crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                        .map_err(debug).map_err(at("bewitched step 3"))?,
                    fence.character_lease_generation,
                )
                .map_err(debug).map_err(at("bewitched step 4"))?,
            )
            .map_err(debug).map_err(at("bewitched step 5"))?;
    }
    h.root.set_test_quest_clock(1_700_000_000).map_err(at("bewitched step 6"))?;
    super::l6_paradox_native_fixtures::step(owner, admitted, -1, 0).await.map_err(at("bewitched step 7"))?;
    assert_eq!(stage(h, SURVEY).await.map_err(at("bewitched step 8"))?, Some(1));
    arrive(owner, admitted, tile(DEFENSE_APPROACH)).await.map_err(at("bewitched step 9"))?;
    super::l6_paradox_native_fixtures::step(owner, admitted, 0, 1).await.map_err(at("bewitched step 10"))?;
    assert!(
        owner
            .runtime
            .lock()
            .await
            .visible_entities()
            .creatures
            .is_empty()
    );
    let site = contribution.selector.position.ok_or("cauldron position")?;
    arrive(owner, admitted, tile(BREW_STAIRS)).await.map_err(at("bewitched step 11"))?;
    // The World event takes ingredients during its days only; firewood fits every round.
    let rule = oteryn_gameplay_world_change::rounds::bewitched().map_err(at("bewitched step 12"))?;
    let starts_at: i64 = sqlx::query_scalar(
        "SELECT extract(epoch FROM (make_date(2026,$1,$2)+time '10:00') AT TIME ZONE 'Europe/Berlin')::bigint",
    )
    .bind(rule.start_month)
    .bind(rule.start_day)
    .fetch_one(&h.pool)
    .await.map_err(at("bewitched step 13"))?;
    let mut capabilities = admitted.continuity.selected_capabilities.as_slice().to_vec();
    capabilities.extend([3, 4, 6, 11, 15, 18]);
    capabilities.sort_unstable();
    capabilities.dedup();
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &capabilities,
        )
        .ok_or("Bewitched item use capabilities")?;
    let wood: u16 = oteryn_gameplay_quests::quest::bewitched::FIREWOOD
        .rsplit_once(".i")
        .ok_or("firewood identity")?
        .1
        .parse::<u16>().map_err(at("bewitched step 14"))?;
    super::qengine_voucher_stories_fixtures::mint(owner, admitted, wood, 1, &mut 811).await.map_err(at("bewitched step 15"))?;
    let use_tool = super::tibia_tales_fixtures::use_tool_at;
    // The survey already fixed the clock; from there it only moves forward.
    h.root.advance_test_quest_clock(starts_at - 1 - 1_700_000_000).map_err(at("bewitched step 16"))?;
    assert_eq!(
        use_tool(owner, admitted, site, 1, u32::from(wood)).await.map_err(at("bewitched step 17"))?,
        UseDisposition::Rejected
    );
    h.root.advance_test_quest_clock(1).map_err(at("bewitched step 18"))?;
    assert_eq!(
        use_tool(owner, admitted, site, 1, u32::from(wood)).await.map_err(at("bewitched step 19"))?,
        UseDisposition::Committed
    );
    assert_eq!(
        stage(h, &contribution.state_ops[0].track).await.map_err(at("bewitched step 20"))?,
        Some(starts_at),
        "the offering opens the ward for a day"
    );

    arrive(owner, admitted, tile(DEFENSE_APPROACH)).await.map_err(at("bewitched step 21"))?;
    super::l6_paradox_native_fixtures::step(owner, admitted, 0, 1).await.map_err(at("bewitched step 22"))?;
    let roster = owner.runtime.lock().await.visible_entities().creatures;
    assert_eq!(
        roster.len(),
        1,
        "the stamped contribution admits its own Bane Bringer"
    );
    assert_eq!(stage(h, DEFENSE).await.map_err(at("bewitched step 23"))?, Some(1));
    let defender = roster.first().ok_or("the ward's own attacker")?;
    let command = admitted.continuity.next_command_id;
    super::grizzly_npc_fixtures::questpc8_campaign::lethal(
        owner,
        admitted,
        defender.actor,
        BANE_BRINGER,
        command,
        1,
    )
    .await.map_err(at("bewitched step 24"))?;
    assert_eq!(stage(h, COUNT).await.map_err(at("bewitched step 25"))?, Some(1));
    assert_eq!(stage(h, DEFENSE).await.map_err(at("bewitched step 26"))?, Some(2));
    let xp = || {
        sqlx::query_scalar::<_, i64>(
            "SELECT total_experience::bigint FROM game_character_progression_state",
        )
        .fetch_one(&h.pool)
    };
    let earned = xp().await.map_err(at("bewitched step 27"))?;
    arrive(
        owner,
        admitted,
        TilePos {
            x: 32733,
            ..tile(REPORT_CAULDRON)
        },
    )
    .await.map_err(at("bewitched step 28"))?;
    let report = object_target(owner, tile(REPORT_CAULDRON), 1).map_err(at("bewitched step 29"))?;
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        use_target(owner, admitted, command, &report).await.map_err(at("bewitched step 30"))?,
        UseDisposition::Committed
    );
    assert_eq!(stage(h, DEFENSE).await.map_err(at("bewitched step 31"))?, Some(3));
    // The quest writer owes the reward and the normal refresh hands it to progression.
    owner.refresh_quest_session(session, false).await;
    assert_eq!(xp().await.map_err(at("bewitched step 32"))?, earned + 1_000);
    let command = admitted.continuity.next_command_id;
    let replay = object_target(owner, tile(REPORT_CAULDRON), 1).map_err(at("bewitched step 33"))?;
    assert_eq!(
        use_target(owner, admitted, command, &replay).await.map_err(at("bewitched step 34"))?,
        UseDisposition::Rejected
    );
    owner.refresh_quest_session(session, false).await;
    assert_eq!(xp().await.map_err(at("bewitched step 35"))?, earned + 1_000);
    let pending: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_xp_obligations
         WHERE transition_key='oteryn:quest-callback/authored-bewitched/finish'",
    )
    .fetch_one(&h.pool)
    .await.map_err(at("bewitched step 36"))?;
    assert_eq!(pending, 0);

    let mut capabilities = admitted
        .continuity
        .selected_capabilities
        .as_slice()
        .to_vec();
    capabilities.push(oteryn_protocol_oteryn::quest_log::CAPABILITY_QUEST_LOG_V1);
    capabilities.sort_unstable();
    capabilities.dedup();
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &capabilities,
        )
        .ok_or("Bewitched Quest Log capability")?;
    let description = native_journal_description_and_resume(
        owner,
        admitted,
        "Bewitched",
        "Finish the contribution",
        true,
    )
    .await.map_err(at("bewitched step 37"))?;
    assert!(
        description.contains("defended the cauldron"),
        "{description}"
    );

    // The next day opens a new defence, without paying for the previous one again.
    for (advance, expected, defense, kills) in [
        (86_399, UseDisposition::Rejected, 3, 1),
        (1, UseDisposition::Committed, 0, 0),
    ] {
        h.root.advance_test_quest_clock(advance).map_err(at("daily restart"))?;
        let command = admitted.continuity.next_command_id;
        let cauldron = object_target(owner, tile(REPORT_CAULDRON), 1)?;
        assert_eq!(use_target(owner, admitted, command, &cauldron).await?, expected);
        assert_eq!(stage(h, DEFENSE).await?, Some(defense));
        assert_eq!(stage(h, COUNT).await?, Some(kills));
        owner.refresh_quest_session(session, false).await;
        assert_eq!(xp().await?, earned + 1_000);
    }
    Ok(())
}
