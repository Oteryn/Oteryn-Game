use super::cyclopedia_fixtures::support::{exchange, exchange_frame};
use super::fixture::{Harness, debug, id, pvp_source_death_fixture};
use super::{
    Dependencies, TestResult, kill_reward_e2e_fixtures::scenario_thread, prepare_current_session,
};
use crate::domain::CharacterId;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::character_info::unix_now_ms;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use oteryn_protocol_oteryn::character_info::{
    CAPABILITY_CHARACTER_INFO_REFUSAL_V1, CAPABILITY_CHARACTER_INFO_V1,
    COMMAND_TYPE_CHARACTER_INFO, PageRequest,
};
use oteryn_protocol_oteryn::cyclopedia_character::{CharacterTab, TabView};
use oteryn_protocol_oteryn::{CommandStatus, encode_command_result, vip};

#[test]
fn p12c_character_info_legacy_refusal_keeps_empty_wire_payload() -> TestResult {
    character_info_refusal(&[CAPABILITY_CHARACTER_INFO_V1], &[])
}

#[test]
fn p12c_character_info_consent_denial_differs_from_storage_failure() -> TestResult {
    character_info_refusal(
        &[
            CAPABILITY_CHARACTER_INFO_V1,
            CAPABILITY_CHARACTER_INFO_REFUSAL_V1,
        ],
        &[1],
    )
}

fn character_info_refusal(supported: &'static [u32], payload: &'static [u8]) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "p12c_consent", true, false).await?;
        prepare_current_session(&h).await?;
        h.seed_appearance_observer().await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let owner = deps.owner(&h, &authority);
        deps.initialize(&owner).await;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(
            owner
                .current_quest_fence(admitted.game_session_id)
                .await
                .map_err(debug)?
                .ok_or("viewer fence")?
                .item_fence(),
        );
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, supported)
                .ok_or("Character Info capability")?;
        assert_eq!(
            admitted.continuity.selected_capabilities.as_slice(),
            supported
        );
        let mut look = vec![4];
        look.extend_from_slice(&id(101));
        let denied =
            exchange_frame(&owner, &mut admitted, 1, COMMAND_TYPE_CHARACTER_INFO, &look).await?;
        sqlx::query("ALTER TABLE game_vip_consents RENAME TO p12c_unavailable_consents")
            .execute(&h.pool)
            .await?;
        let failed = exchange(&owner, &mut admitted, 2, COMMAND_TYPE_CHARACTER_INFO, &look).await;
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        assert_eq!(failed?, (CommandStatus::Rejected, vec![]));
        assert_eq!(
            denied,
            encode_command_result(1, 1, 1, CommandStatus::Rejected, payload).map_err(debug)?,
        );
        Ok(())
    })
}

#[test]
fn p12c_history_windows_keep_eligible_kill_participation() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "p12c_history", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        pvp_source_death_fixture::seed_root(&h.pool, 41, 60, 42).await?;
        let deps = Dependencies::new()?;
        let owner = deps.owner(&h, &authority);
        let fence = owner
            .current_quest_fence(deps.admitted.game_session_id)
            .await
            .map_err(debug)?
            .ok_or("viewer fence")?
            .item_fence();
        let now = unix_now_ms();
        let day = 86_400_000_i64;
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role = replica")
            .execute(&mut *tx)
            .await?;
        let at = [now - 29 * day, now - 40 * day, now - 71 * day];
        let occurrences = [230, 231, 232, 233, 234].map(|seed| id(seed).to_vec());
        sqlx::query(
            "INSERT INTO game_character_death_receipts(
            death_occurrence_id,command_binding,policy_digest,character_id,
            original_character_revision,committed_character_revision,level_before,level_after,
            experience_before,experience_after,experience_lost,blessings_before,blessings_after,
            lost_item_ids,death_world_id,death_channel_id,death_spatial_position,
            death_map_revision,respawn_position,death_policy_revision,profile_revision,
            ruleset_revision,content_revision,simulation_revision,evidence_revision,
            declaration_revision,policy_revision,reward_revision,committed_at)
         SELECT encode(source,'hex')::uuid, decode('01','hex'), decode(repeat('01',32),'hex'),
            encode(CASE WHEN n <= 2 THEN $1 ELSE $2 END,'hex')::uuid,
            n, n+1, 20, 20, 0, 0, 0, '{}', '{}', '{}',
            encode($3,'hex')::uuid, encode($4,'hex')::uuid, decode('01','hex'), 'fixture',
            decode('01','hex'), 'fixture', 'fixture', 'fixture', 'fixture', 'fixture',
            'fixture', 'fixture', 'fixture', 'fixture', at
         FROM unnest($5::bytea[], $6::bigint[]) WITH ORDINALITY AS deaths(source,at,n)",
        )
        .bind(id(41).as_slice())
        .bind(id(60).as_slice())
        .bind(id(42).as_slice())
        .bind(id(43).as_slice())
        .bind(&occurrences[..])
        .bind([at[0], at[1], at[1], at[2], at[1]].as_slice())
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO game_character_unjustified_points
            (character_id, death_occurrence_id, victim_character_id, points_milli, committed_at)
            SELECT encode($1,'hex')::uuid, death_occurrence_id, encode($2,'hex')::uuid,
                1, to_timestamp(committed_at::double precision/1000)
            FROM game_character_death_receipts WHERE death_occurrence_id=encode($3,'hex')::uuid",
        )
        .bind(id(41).as_slice())
        .bind(id(60).as_slice())
        .bind(id(234).as_slice())
        .execute(&mut *tx)
        .await?;
        sqlx::query("INSERT INTO game_character_player_kill_credits
            (character_id, death_occurrence_id, committed_at, final_blow)
            SELECT encode($1,'hex')::uuid, death_occurrence_id, committed_at, false
            FROM game_character_death_receipts WHERE death_occurrence_id IN (encode($2,'hex')::uuid, encode($3,'hex')::uuid)")
            .bind(id(41).as_slice()).bind(id(232).as_slice()).bind(id(233).as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;

        let character = CharacterId::from_bytes(id(41)).map_err(debug)?;
        let page = PageRequest {
            offset: 0,
            limit: 50,
        };
        let summary = h
            .root
            .read_character_info(&authority, character, character, page, now)
            .await
            .map_err(debug)?;
        let deaths = h
            .root
            .read_cyclopedia_character_tab(
                &authority,
                &h.node,
                fence,
                character,
                CharacterTab::RecentDeaths,
                page,
                now,
            )
            .await
            .map_err(debug)?;
        let kills = h
            .root
            .read_cyclopedia_character_tab(
                &authority,
                &h.node,
                fence,
                character,
                CharacterTab::RecentPvpKills,
                page,
                now,
            )
            .await
            .map_err(debug)?;
        let credits = h
            .root
            .read_player_kill_credits(&authority, &h.node, fence, page)
            .await
            .map_err(debug)?;
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;

        assert_eq!(summary.get(65..69), Some([1, 0, 2, 0].as_slice()));
        assert!(
            matches!(deaths, TabView::RecentDeaths(rows) if rows.len() == 1 && rows[0].0 == at[0])
        );
        assert!(
            matches!(kills, TabView::RecentPvpKills(rows) if rows.len() == 1 && rows[0].0 == at[1])
        );
        assert_eq!(credits.len(), 1);
        assert_eq!(credits[0].at_unix_ms, at[1]);
        assert!(!credits[0].final_blow);
        Ok(())
    })
}

const VIP_WITH_PRESENCE: &[u32] = &[6, 7, vip::CAPABILITY_VIP_V1, 258];

#[test]
fn p12c_vip_legacy_holder_unavailable_keeps_empty_view_bytes() -> TestResult {
    vip_unavailable(VIP_WITH_PRESENCE, b"\x08\x09\x10\x00\x18\x00\x20\x00")
}

#[test]
fn p12c_vip_holder_and_relay_unavailability_are_distinct() -> TestResult {
    vip_unavailable(
        &[
            6,
            7,
            vip::CAPABILITY_VIP_V1,
            258,
            vip::CAPABILITY_VIP_UNAVAILABLE_DETAIL_V1,
        ],
        b"\x08\x09\x10\x00\x18\x00\x20\x00\x2a\x1f{\"reason\":\"holder_unavailable\"}",
    )
}

fn vip_unavailable(supported: &'static [u32], holder_bytes: &'static [u8]) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "p12c_vip_holder", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let owner = deps.owner(&h, &authority);
        let mut admitted = deps.admitted;
        admitted.item_fence = Some(
            owner
                .current_quest_fence(admitted.game_session_id)
                .await
                .map_err(debug)?
                .ok_or("viewer fence")?
                .item_fence(),
        );
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, supported)
                .ok_or("VIP presence capability")?;
        assert_eq!(
            admitted.continuity.selected_capabilities.as_slice(),
            supported
        );
        let kind = vip::COMMAND_TYPE_VIP_LIST;
        let request = [8, 2, 16, 1]; // Remove entry 1.
        let held = crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?;
        let busy = owner
            .vip_command(admitted, 1, kind, &request)
            .await
            .ok_or("busy holder reply")?;
        held.run(|_, _| Box::pin(async { Ok(()) })).await?;
        let unavailable = owner
            .vip_command(admitted, 1, kind, &request)
            .await
            .ok_or("relay-down reply")?;
        let replay = owner
            .vip_command(admitted, 1, kind, &request)
            .await
            .ok_or("retained relay-down reply")?;
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        assert_eq!(busy, holder_bytes);
        let busy = vip::decode_result(&busy).map_err(debug)?;
        let relay = vip::decode_result(&unavailable).map_err(debug)?;
        assert_eq!(replay, unavailable);
        assert_eq!((busy.code, relay.code), (9, 9));
        if supported.contains(&vip::CAPABILITY_VIP_UNAVAILABLE_DETAIL_V1) {
            assert_eq!(busy.view, r#"{"reason":"holder_unavailable"}"#);
            assert_ne!(busy.view, relay.view);
        } else {
            assert!(busy.view.is_empty());
        }
        Ok(())
    })
}
