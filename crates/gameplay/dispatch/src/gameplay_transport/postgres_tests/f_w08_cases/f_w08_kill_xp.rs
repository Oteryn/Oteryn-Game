use super::cyclopedia_fixtures::support::exchange;
use super::fixture::{Harness, debug, run};
use super::questpc7_native_deaths_fixtures::{lethal_creature, prepare_native_hunter};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::animus_mastery::{
    CAPABILITY_ANIMUS_MASTERY_V1, CAPABILITY_ANIMUS_MASTERY_XP_V1,
    COMMAND_TYPE_ANIMUS_MASTERY_XP_QUERY, encode_xp_page,
};

#[test]
fn f_w08_mastered_species_applies_first_and_capped_xp_tiers_before_event_rate_once() -> TestResult {
    const NAME: &str =
        "f_w08_mastered_species_applies_first_and_capped_xp_tiers_before_event_rate_once";
    const SPECIES: &str = "oteryn:creature.dragon_hatchling";
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(NAME, || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "w08_kill_xp", false, false).await?;
            prepare_current_session(&h).await?;
            let world = super::fixture::fence(1)?.runtime_scope.world_id();
            let (controller, pin) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    world,
                    "content-1",
                )?;
            let active = controller.active().ok_or("active content")?;
            let room = pin.qualified_room().clone();
            let frame = pin.frame_binding().digest();
            let deps = Dependencies::with_content_and_capacity(
                pin.into_channel_pin(),
                room,
                crate::spell::cast::v1_spell_book().map_err(debug)?,
                16,
            )?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(active);
            let mut admitted = deps.admitted;
            sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
                .bind(admitted.world_id.as_bytes().as_slice()).bind(admitted.channel_id.as_bytes().as_slice())
                .execute(&h.pool).await?;
            sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
                .bind(admitted.world_id.as_bytes().as_slice()).bind(admitted.channel_id.as_bytes().as_slice())
                .bind(active.identity().server_artifact_digest().as_slice())
                .bind(active.identity().client_artifact_digest().as_slice()).bind(frame.as_slice())
                .execute(&h.pool).await?;
            super::srx3_activity_source_fixture::prepare_player(&h, &owner, &mut admitted, 50)
                .await?;
            prepare_native_hunter(&owner, &admitted).await?;
            let offered = crate::gameplay_transport::animus_mastery::offered(
                owner.offered_capabilities(),
                owner.animus_mastery_available(),
            );
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                &offered,
                &[
                    CAPABILITY_ANIMUS_MASTERY_V1,
                    CAPABILITY_ANIMUS_MASTERY_XP_V1,
                ],
            )
            .ok_or("XP capability")?;
            let event = Schedule::parse(
                r#"{"events":[{"name":"w08-parity","startdate":"01/01/2030","enddate":"01/02/2030","ingame":{"exprate":300}}]}"#,
            ).map_err(debug)?;
            let _event_clock = test_clock::set(event, 1_893_456_000);

            let mut keys = Vec::new();
            // The bonus starts at 2%, adds 0.1% per ten species, and caps at 4%.
            // https://tibia.fandom.com/wiki/Animus_Mastery
            for (stage, (count, bonus, base, award)) in [
                (1, 200, 188, 564),
                (10, 210, 188, 564),
                (200, 400, 192, 576),
                (210, 400, 192, 576),
                // At the next save the same kill earns floor(185 * 1.25) before mastery.
                (210, 400, 240, 720),
            ]
            .into_iter()
            .enumerate()
            {
                let fence = owner
                    .current_quest_fence(admitted.game_session_id)
                    .await
                    .map_err(|()| "mastery fence")?
                    .ok_or("current character")?;
                let new_keys: Vec<_> = (keys.len()..count)
                    .map(|index| {
                        if index == 0 {
                            SPECIES.to_owned()
                        } else {
                            format!("oteryn:creature.w08_fixture_{index:03}")
                        }
                    })
                    .collect();
                // Reverse acquisition order within each group. The list is byte-sorted.
                for key in new_keys.iter().rev() {
                    assert!(
                        h.root
                            .complete_animus_mastery(&authority, &h.node, fence, key)
                            .await
                            .map_err(debug)?
                    );
                }
                keys.extend(new_keys);
                assert!(
                    !h.root
                        .complete_animus_mastery(&authority, &h.node, fence, SPECIES)
                        .await
                        .map_err(debug)?
                );
                let query_id = admitted.continuity.next_command_id;
                assert_eq!(
                    exchange(
                        &owner,
                        &mut admitted,
                        query_id,
                        COMMAND_TYPE_ANIMUS_MASTERY_XP_QUERY,
                        &[0, 0, 0, 50]
                    )
                    .await?,
                    (
                        CommandStatus::Accepted,
                        encode_xp_page(bonus, u16::try_from(count)?, &keys[..count.min(50)])
                            .ok_or("XP page")?
                    )
                );
                assert_eq!(
                    h.root
                        .read_animus_masteries(&authority, fence.character_id)
                        .await
                        .map_err(debug)?,
                    keys
                );

                let target = {
                    let mut runtime = owner.runtime.lock().await;
                    if stage == 4 {
                        runtime.install_seasonal_events(&[
                            oteryn_gameplay_world_change::seasonal::SPRING.into(),
                        ]);
                    }
                    let player = runtime
                        .read_actor_position(deps.actor)
                        .map_err(debug)?
                        .position();
                    let at = MovementLocalPosition {
                        x: player.x + 1,
                        ..player
                    };
                    let health = runtime
                        .companion_policy(SPECIES)
                        .map_err(debug)?
                        .maximum_health;
                    let target = runtime
                        .admit_encounter_actor(SPECIES, health, at)
                        .map_err(debug)?;
                    runtime
                        .install_creature_policy(target, SPECIES)
                        .map_err(debug)?;
                    target
                };
                let experience = async || {
                    Ok::<_, Box<dyn std::error::Error>>(
                        h.root
                            .read_character_progression(&authority, fence.character_id)
                            .await
                            .map_err(debug)?
                            .ok_or("Character progression")?
                            .total_experience
                            .get(),
                    )
                };
                let before_xp = experience().await?;
                let before = reward_totals(&h).await?;
                lethal_creature(
                    &owner,
                    &admitted,
                    target,
                    5_000 + u64::try_from(stage)?,
                    SPECIES,
                )
                .await?;
                let after = reward_totals(&h).await?;
                // The hatchling gives 185 raw XP. Truncate the mastery increase
                // before applying triple XP, and pay the duplicate lethal event once.
                assert_eq!(after, (before.0 + 1, before.1 + base, before.2 + award));
                assert_eq!(experience().await? - before_xp, award);
            }

            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })?;
    eprintln!("POSTGRES_CASE_COMPLETED {NAME}");
    Ok(())
}

async fn reward_totals(h: &Harness) -> TestResult<(i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT count(*), COALESCE(sum(base_xp), 0)::bigint,
            (SELECT COALESCE(sum(xp_awarded), 0)::bigint FROM game_party_kill_xp_members)
         FROM game_party_kill_xp_receipts",
    )
    .fetch_one(&h.pool)
    .await?)
}
