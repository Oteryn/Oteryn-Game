use super::fixture::{Harness, debug, run};
use super::{
    Dependencies, ReconciledCharacterAuthority, TestResult, maintain_ready, prepare_current_session,
};
use crate::content::{CollisionClass, LogicalCell, qualify_native_entry_room};
use crate::durability::platform_streams::enforcement_wire::{
    Code, Command, EnforcementResult, Intent, Profile, RuntimeEffect, State,
};
use crate::foundation::{ChannelContentPin, CharacterLease, MovementLocalPosition};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};

#[test]
fn platform_jail_admission_escape_revoke_and_expiry_use_current_channel_owner() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async |admin| {
                let h = Harness::create_with_admission_seed(admin, "platform_jail", true, false)
                    .await?;
                let result = lifecycle(&h).await;
                h.cleanup().await?;
                result
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "JAIL PostgreSQL test thread failed")?
        .map_err(Into::into)
}

async fn lifecycle(h: &Harness) -> TestResult {
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut command = Command::parse(include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../docs/contracts/fixtures/game-enforcement-wire-v1/command-apply.json"
    )))
    .ok_or("enforcement APPLY fixture")?;
    command.profile = Profile::Jail;
    let (account, character): (String, String) = sqlx::query_as(
        "SELECT account_id::text, character_id::text FROM game_character_roots LIMIT 1",
    )
    .fetch_one(&h.pool)
    .await?;
    command.account_id = account;
    command.character_id = character;
    let world = super::fixture::fence(1)?.runtime_scope.world_id();
    let room = qualify_native_entry_room(world).map_err(debug)?;
    let entry = room.entry_start();
    let temple = MovementLocalPosition {
        x: entry.x,
        y: entry.y,
        floor: entry.floor,
    };
    let cells = room.movement_cells();
    let (jail, exit) = [
        (-1, 0, StepDirection::East),
        (1, 0, StepDirection::West),
        (0, -1, StepDirection::South),
        (0, 1, StepDirection::North),
    ]
    .into_iter()
    .find_map(|(dx, dy, exit)| {
        let jail = MovementLocalPosition {
            x: temple.x + dx,
            y: temple.y + dy,
            ..temple
        };
        let cell = LogicalCell {
            x: jail.x,
            y: jail.y,
            z: i32::from(jail.floor),
        };
        (cells.index().lookup(cells.scope(), cell).ok() == Some(CollisionClass::Walkable)
            && !crate::map::floor::is_teleport(cells, cell))
        .then_some((jail, exit))
    })
    .ok_or("walkable adjacent fixture jail cell")?;
    let pin = ChannelContentPin::from_activation(
        world,
        1,
        cells.scope().generation_digest,
        [2; 32],
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (entry.x, entry.y, entry.floor),
    );
    let mut deps = Dependencies::with_content(
        pin,
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let until = command.expires_at_ms.ok_or("expiry")?;
    clock(h, command.effective_at_ms.ok_or("start")?).await?;
    sqlx::query("UPDATE game_platform_enforcement_configuration SET enabled = true, supported_policy_revision = 1").execute(&h.pool).await?;
    assert_eq!(
        decide(h, &authority, &command).await?.result_code,
        Code::Unsupported
    );
    command.operation_id = uuid(801);
    sqlx::query(
        "INSERT INTO game_platform_enforcement_jail_worlds VALUES
        (encode($1,'hex')::uuid,$2,$3,$4,$5,$6,$7)",
    )
    .bind(world.as_bytes().as_slice())
    .bind(jail.x)
    .bind(jail.y)
    .bind(jail.floor)
    .bind(temple.x)
    .bind(temple.y)
    .bind(temple.floor)
    .execute(&h.pool)
    .await?;
    let offline = decide(h, &authority, &command).await?;
    assert_eq!(
        (offline.state, offline.runtime_effect),
        (State::Applied, RuntimeEffect::OnNextAdmission)
    );

    prepare_current_session(h).await?;
    {
        let mut item = super::fixture::fence(1)?.item_fence();
        item.character_lease_generation = 2;
        deps.admitted.item_fence = Some(item);
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                deps.actor,
                deps.admitted.game_session_id,
                CharacterLease::new(
                    crate::foundation::CharacterId::decode(&super::fixture::id(41))
                        .map_err(debug)?,
                    2,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
    }
    let mut owner = deps.owner(h, &authority);
    std::sync::Arc::get_mut(&mut owner.states)
        .ok_or("exclusive test state")?
        .platform_jail_enabled = true;
    deps.initialize(&owner).await;
    maintain_ready(&h.root).await?;
    assert!(owner.reconcile_jail(deps.admitted).await);
    assert_eq!(
        deps.runtime
            .lock()
            .await
            .read_actor_position(deps.actor)
            .map_err(debug)?
            .position(),
        jail
    );
    assert_ne!(
        owner.step(deps.actor, exit).await.disposition,
        StepDisposition::Moved
    );

    command.operation_id = uuid(802);
    command.intent = Intent::Replace;
    command.decision_revision = 2;
    command.prior_decision_revision = Some(1);
    assert_eq!(
        decide(h, &authority, &command).await?.state,
        State::AcceptedPending
    );
    maintain_ready(&h.root).await?;
    assert!(owner.reconcile_jail(deps.admitted).await);
    let replaced = decide(h, &authority, &command).await?;
    assert_eq!(
        (replaced.state, replaced.runtime_effect),
        (State::Replaced, RuntimeEffect::OnlineApplied)
    );
    assert_eq!(decide(h, &authority, &command).await?, replaced);

    let mut revoke = command.clone();
    revoke.operation_id = uuid(803);
    revoke.intent = Intent::Revoke;
    revoke.decision_revision = 3;
    revoke.prior_decision_revision = Some(2);
    revoke.effective_at_ms = None;
    revoke.expires_at_ms = None;
    assert_eq!(
        decide(h, &authority, &revoke).await?.state,
        State::AcceptedPending
    );
    maintain_ready(&h.root).await?;
    assert!(owner.reconcile_jail(deps.admitted).await);
    assert_eq!(
        deps.runtime
            .lock()
            .await
            .read_actor_position(deps.actor)
            .map_err(debug)?
            .position(),
        temple
    );
    let revoked = decide(h, &authority, &revoke).await?;
    assert_eq!(
        (revoked.state, revoked.runtime_effect),
        (State::Revoked, RuntimeEffect::OnlineApplied)
    );

    command.operation_id = uuid(804);
    command.decision_revision = 4;
    command.prior_decision_revision = Some(3);
    assert_eq!(
        decide(h, &authority, &command).await?.state,
        State::AcceptedPending
    );
    maintain_ready(&h.root).await?;
    assert!(owner.reconcile_jail(deps.admitted).await);
    let online = decide(h, &authority, &command).await?;
    assert_eq!(online.runtime_effect, RuntimeEffect::OnlineApplied);
    clock(h, until).await?;
    command.operation_id = uuid(805);
    command.intent = Intent::Expire;
    command.prior_decision_revision = None;
    command.effective_at_ms = None;
    command.expires_at_ms = None;
    command.reason_code = None;
    assert_eq!(
        decide(h, &authority, &command).await?.state,
        State::AcceptedPending
    );
    maintain_ready(&h.root).await?;
    assert!(owner.reconcile_jail(deps.admitted).await);
    assert_eq!(
        deps.runtime
            .lock()
            .await
            .read_actor_position(deps.actor)
            .map_err(debug)?
            .position(),
        temple
    );
    let expired = decide(h, &authority, &command).await?;
    assert_eq!(
        (expired.state, expired.runtime_effect),
        (State::Expired, RuntimeEffect::OnlineApplied)
    );
    Ok(())
}

fn uuid(n: u16) -> String {
    format!("019a0000-0000-7000-8000-{n:012}")
}

async fn clock(h: &Harness, now: i64) -> TestResult {
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "CREATE OR REPLACE FUNCTION game_platform_enforcement_now_ms()
         RETURNS BIGINT LANGUAGE sql SET search_path=pg_catalog,public AS $$ SELECT {now}::bigint $$"
    ))).execute(&h.pool).await?;
    Ok(())
}

async fn decide(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    command: &Command,
) -> TestResult<EnforcementResult> {
    maintain_ready(&h.root).await?;
    let input = command.encode().ok_or("canonical JAIL command")?;
    let raw = h
        .root
        .decide_platform_enforcement(authority, &h.node, &input)
        .await
        .map_err(debug)?;
    let result = EnforcementResult::parse(&raw).ok_or("canonical JAIL receipt")?;
    let delivered: Vec<u8> = sqlx::query_scalar(
        "SELECT result_bytes FROM game_platform_enforcement_result_outbox
         WHERE operation_id = $1::uuid AND receipt_revision = $2",
    )
    .bind(&command.operation_id)
    .bind(i32::from(result.receipt_revision))
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(delivered, raw);
    Ok(result)
}
