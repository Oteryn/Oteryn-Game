use super::cyclopedia_fixtures::support::exchange;
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::party::CAPABILITY_PARTY_V1;
use oteryn_protocol_oteryn::party_skull::{
    CAPABILITY_PARTY_SKULL_V1, CAPABILITY_PVP_SITUATION_ID_V1, COMMAND_TYPE_PARTY_SKULL_QUERY,
    PvpStatus,
};
use oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES;

#[test]
fn pvp_status_overflow_preserves_skull_timer_on_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "PvP status overflow worker failed")??;
    Ok(())
}

fn scenario() -> TestResult {
    run(async |admin| {
        reset();
        let h =
            Harness::create_with_admission_seed(admin, "pvp_status_overflow", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let owner = deps.owner(&h, &authority);
        deps.initialize(&owner).await;
        let fence = owner
            .current_quest_fence(deps.admitted.game_session_id)
            .await
            .map_err(debug)?
            .ok_or("current session")?
            .item_fence();
        let scope_generation = {
            let mut runtime = deps.runtime.lock().await;
            runtime
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            runtime
                .bind_attacker_lease(
                    deps.actor,
                    deps.admitted.game_session_id,
                    crate::foundation::CharacterLease::new(
                        crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                            .map_err(debug)?,
                        fence.character_lease_generation,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
            runtime.binding().scope_generation().get()
        };
        let mut admitted = deps.admitted;
        admitted.item_fence = Some(fence);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        const LEGACY: [u32; 3] = [
            CAPABILITY_WORLD_SPATIAL_ENTITIES,
            CAPABILITY_PARTY_V1,
            CAPABILITY_PARTY_SKULL_V1,
        ];
        let identified = [LEGACY.as_slice(), &[CAPABILITY_PVP_SITUATION_ID_V1]].concat();
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO game_character_roots
            (character_id,account_id,world_id,lifecycle,character_revision,profile_revision,
             ruleset_revision,content_revision,starter_template_revision,name,sex,creation_vocation)
            SELECT ('01900100-0000-7000-8000-' || lpad(n::text,12,'0'))::uuid,
                   account_id,world_id,lifecycle,1,profile_revision,
                   ruleset_revision,content_revision,starter_template_revision,'PvP Peer ' || chr(97+n/26) || chr(97+n%26),2,'knight'
            FROM game_character_roots CROSS JOIN generate_series(1,65) AS peer(n)
            WHERE character_id=encode($1,'hex')::uuid")
            .bind(id(41).as_slice()).execute(&mut *tx).await?;
        sqlx::query(
            "INSERT INTO game_character_pvp_state(character_id,world_id,skull,skull_until)
            SELECT character_id,world_id,1,transaction_timestamp()+interval '1 day'
            FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(id(41).as_slice())
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO game_character_pvp_aggression
            (attacker,target,until_at,scope_generation,attacker_placement,target_placement)
            SELECT CASE WHEN n%2=0 THEN observer ELSE peer END,
                   CASE WHEN n%2=0 THEN peer ELSE observer END,
                   transaction_timestamp()+interval '5 minutes'+n*interval '1 second',
                   $2::text::numeric,
                   CASE WHEN n%2=0 THEN $3 ELSE uuid_send(peer) END,
                   CASE WHEN n%2=0 THEN uuid_send(peer) ELSE $3 END
            FROM generate_series(1,65) AS peers(n)
            CROSS JOIN LATERAL (SELECT encode($1,'hex')::uuid AS observer,
                ('01900100-0000-7000-8000-' || lpad(n::text,12,'0'))::uuid AS peer) ids",
        )
        .bind(id(41).as_slice())
        .bind(scope_generation.to_string())
        .bind(deps.actor.placement_identity().as_slice())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        for (selection, with_ids) in [(LEGACY.as_slice(), false), (identified.as_slice(), true)] {
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(owner.offered_capabilities(), selection)
                    .ok_or("PvP capability selection")?;
            let id = admitted.continuity.next_command_id;
            let (status, bytes) = exchange(
                &owner,
                &mut admitted,
                id,
                COMMAND_TYPE_PARTY_SKULL_QUERY,
                &[8, 1],
            )
            .await?;
            assert_eq!(status, CommandStatus::Accepted);
            let pvp = PvpStatus::decode(&bytes).map_err(debug)?;
            assert_eq!(pvp.skull, 4);
            assert!(pvp.remaining_ms > 0);
            assert_eq!(pvp.situations.len(), 64);
            assert_eq!(
                pvp.situations.iter().filter(|edge| edge.incoming).count(),
                32
            );
            assert!(
                pvp.situations
                    .iter()
                    .all(|edge| edge.situation_id.is_some() == with_ids)
            );
        }
        eprintln!("PVP_STATUS_OVERFLOW POSTGRES_CASE_COMPLETED");
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
