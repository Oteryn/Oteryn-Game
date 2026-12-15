//! Mage Tower death receipts feed the spectator qualification and Mageslayer.
use crate::bestiary_postgres_harness as fixture;
use crate::durability::world_event::changes::counters::{
    CounterKind, CreditEvent, CreditOutcome, SpectatorQualification, bindings,
};
use crate::foundation::{CharacterId, RuntimeScopeRefV1, ScopeOwnershipGeneration};
use oteryn_gameplay_world_change::counter::{
    MAGES_TOWER_WORLD_KILLS, MAGESLAYER, PERSONAL_PHASE_GATES, PersonalPhaseGate,
};

#[test]
fn worldchg_postgres_mage_tower_personal_gate_and_mageslayer_are_receipted() -> fixture::TestResult
{
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            fixture::runtime()
                .map_err(fixture::debug)?
                .block_on(async {
                    let h = fixture::Harness::create(admin, "worldchg_mage_tower", false).await?;
                    let result = exercise(&h).await;
                    h.cleanup().await?;
                    result
                })
                .map_err(fixture::debug)
        })?
        .join()
        .map_err(|_| "Mage Tower PG thread failed")?
        .map_err(Into::into)
}

async fn exercise(h: &fixture::Harness) -> fixture::TestResult {
    let scope = fixture::scope()?;
    let RuntimeScopeRefV1::Channel {
        world_id,
        channel_id,
    } = scope
    else {
        return Err("channel fixture".into());
    };
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,1,$2,'map-1',$2,$2,$2,'TIBIA_SERVER_SAVE_BERLIN_06',1,'2031-06-13T12:00:00Z','2031-06')")
        .bind(world_id.as_bytes().as_slice()).bind([7_u8; 32].as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(world_id.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
    let day = h
        .root
        .world_changes(world_id, 1)
        .await?
        .ok_or("world changes")?;
    let seal = h.recovery.seal_current().map_err(fixture::debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(fixture::debug)?;
    let character =
        CharacterId::decode(&fixture::id(fixture::CHARACTER)).map_err(fixture::debug)?;
    let generation = ScopeOwnershipGeneration::new(1).map_err(fixture::debug)?;
    let [gate] = PERSONAL_PHASE_GATES;
    let sources = &bindings()?.definitions[gate.kind.index()].sources;
    let event = |lane: u8, ordinal: u32| -> fixture::TestResult<CreditEvent> {
        let source = sources
            .iter()
            .find(|source| source.lane == lane)
            .ok_or("lane")?;
        let [x, _, y, _, floor, _] = source.area;
        let mut occurrence = world_id.as_bytes().to_vec();
        occurrence.extend_from_slice(channel_id.as_bytes());
        occurrence.extend_from_slice(&generation.get().to_be_bytes());
        occurrence.extend_from_slice(&ordinal.to_be_bytes());
        occurrence.extend_from_slice(&1_u64.to_be_bytes());
        Ok(CreditEvent {
            source_kind: 1,
            occurrence,
            credits: bindings()?.credits(&source.creature, (x, y, i16::try_from(floor)?)),
            counter_generations: day.counter_generations,
            occurred_at_ms: 100,
            character: Some(character),
        })
    };
    let death = async |lane, ordinal| {
        Ok::<_, Box<dyn std::error::Error>>(
            h.root
                .credit_world_change_event(
                    &authority,
                    &h.node,
                    scope,
                    generation,
                    1,
                    event(lane, ordinal)?,
                )
                .await?,
        )
    };
    let awards =
        async || {
            sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM game_account_achievement_grant_requests WHERE achievement_key=$1",
        ).bind(MAGESLAYER).fetch_one(&h.pool).await
        };
    let unchanged = CreditOutcome::Applied {
        phase_changed: false,
    };
    assert_eq!(death(1, 1).await?, unchanged);
    assert_eq!(death(1, 1).await?, CreditOutcome::AlreadyApplied);
    assert_eq!(awards().await?, 0);
    assert_eq!(death(1, 2).await?, unchanged);
    assert_eq!(awards().await?, 1);

    // Seed the World and personal counts independently just below the rule thresholds.
    sqlx::query(
        "UPDATE game_world_change_counters
         SET state=jsonb_set(state,'{counts,0}',to_jsonb($3::bigint))
         WHERE world_id=encode($1,'hex')::uuid AND change_key=$2",
    )
    .bind(world_id.as_bytes().as_slice())
    .bind(gate.kind.key())
    .bind(i64::try_from(MAGES_TOWER_WORLD_KILLS - 1)?)
    .execute(&h.pool)
    .await?;
    sqlx::query(
        "INSERT INTO game_world_change_personal_counters(world_id,change_key,character_id,counter)
         VALUES(encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid,$4::bigint)",
    )
    .bind(world_id.as_bytes().as_slice())
    .bind(gate.kind.key())
    .bind(character.as_bytes().as_slice())
    .bind(i64::try_from(gate.minimum - 1)?)
    .execute(&h.pool)
    .await?;
    assert_eq!(death(0, 3).await?, unchanged);
    assert_eq!(death(0, 3).await?, CreditOutcome::AlreadyApplied);
    assert_eq!(
        death(1, 4).await?,
        CreditOutcome::Applied {
            phase_changed: true
        }
    );
    assert_eq!(awards().await?, 1);

    // A spectator with no row in this World must not inherit the other player's qualification.
    let visitor =
        CharacterId::decode(&fixture::id(fixture::CHARACTER + 1)).map_err(fixture::debug)?;
    let mut context = ([character, visitor], SpectatorQualification::new());
    assert!(
        h.root
            .project_world_change_counters(
                &authority,
                &h.node,
                scope,
                generation,
                1,
                &mut context,
                |context, gate: PersonalPhaseGate| {
                    assert_eq!(gate.kind, CounterKind::MagesTower);
                    Ok(context.0.to_vec())
                },
                |context, day, qualification, _projection| {
                    assert_eq!(day.counter_stages[CounterKind::MagesTower.index()], 2);
                    context.1 = qualification.clone();
                    Ok(())
                }
            )
            .await?
    );
    assert_eq!(
        context.1.get(&(gate.kind, *character.as_bytes())),
        Some(&true)
    );
    assert_eq!(
        context.1.get(&(gate.kind, *visitor.as_bytes())),
        Some(&false)
    );
    Ok(())
}
