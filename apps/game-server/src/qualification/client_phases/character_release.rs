fn character_release_need(clients: &SeamClients<'_>, index: usize) -> verdict::Need {
    verdict::Need::Fixture {
        world: clients.world,
        character: clients.characters[index],
    }
}

/// The need of a row that is about to start. An earlier row's release timeout blocks it
/// only while the fixture is still held: the gate clears a release that came late.
async fn fixture_need(clients: &SeamClients<'_>, index: usize) -> verdict::Need {
    let need = character_release_need(clients, index);
    if let Err(error) = verdict::Harness::global()
        .fixture_gate(need, index, async || {
            fixture_released_now(clients, index).await
        })
        .await
    {
        evidence(&format!("e2e_row_need account={index} error={error}"));
    }
    need
}

// Why a release wait ended without the terminal release.
enum ReleaseError {
    /// The session was still live or in grace when the deadline passed.
    Unreleased(Box<dyn std::error::Error>),
    /// The database did not answer, so the fixture's state is unknown.
    Unreadable(Box<dyn std::error::Error>),
}

// A journey can lose its socket before logout, or be cancelled by its deadline.
// Fresh admission must observe the owning server's terminal release, including
// control-loss detection and grace; qualification never edits session state.
// The first timeout per fixture is the root; later waits on it look once more
// and then fail at once.
async fn wait_character_released(clients: &SeamClients<'_>, index: usize) -> TestResult {
    let harness = verdict::Harness::global();
    let need = character_release_need(clients, index);
    harness
        .fixture_gate(need, index, async || {
            fixture_released_now(clients, index).await
        })
        .await?;
    wait_fixture_released(clients, index)
        .await
        .map_err(|error| match error {
            ReleaseError::Unreleased(error) => harness.fixture_failed(need, index, error.as_ref()),
            ReleaseError::Unreadable(error) => {
                verdict::Harness::fixture_unreadable(index, error.as_ref())
            }
        })?;
    character_prep::restore_pending_origin(clients, index).await
}

// Rows may only inherit a released character. One that an earlier row already
// failed to release blocks the rows that use it, through their own admission,
// and not every row of the batch. `Ok(false)` is such an earlier row's hold.
async fn release_unless_blocked(clients: &SeamClients<'_>, index: usize) -> TestResult<bool> {
    let Err(error) = wait_character_released(clients, index).await else {
        return Ok(true);
    };
    evidence(&format!("e2e_row_release account={index} error={error}"));
    match verdict::classify(error.as_ref()) {
        verdict::Cause::BlockedBy { root } if !verdict::Harness::global().owns(&root) => Ok(false),
        _ => Err(error),
    }
}

// Outside a row nothing else reports the failure, so every fixture counts. The
// caller keeps the error for the end of the stage and runs the next journeys.
async fn all_characters_released(clients: &SeamClients<'_>) -> TestResult {
    let mut failure: TestResult = Ok(());
    for index in 0..clients.accounts.len() {
        let released = wait_character_released(clients, index).await;
        // Only the first error is returned, so each one is printed here.
        if let Err(error) = &released {
            evidence(&format!(
                "world_fixture phase=terminal_release account={index} error={error}"
            ));
        }
        failure = failure.and(released);
    }
    failure
}

async fn fixture_released(
    clients: &SeamClients<'_>,
    index: usize,
    connection: &mut sqlx::PgConnection,
) -> TestResult<bool> {
    Ok(!sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM game_durability_reconnect_sessions \
         WHERE world_id=encode($1,'hex')::uuid AND session_state<>3 \
         AND (account_id=$2::text::uuid OR character_id=encode($3,'hex')::uuid))",
    )
    .bind(clients.world.as_slice())
    .bind(&clients.accounts[index])
    .bind(clients.characters[index].as_slice())
    .fetch_one(connection)
    .await?)
}

const RELEASE_READ_LIMIT: Duration = Duration::from_secs(2);

async fn fixture_released_now(clients: &SeamClients<'_>, index: usize) -> TestResult<bool> {
    tokio::time::timeout(RELEASE_READ_LIMIT, async {
        let mut connection = sqlx::PgConnection::connect(clients.url).await?;
        let released = fixture_released(clients, index, &mut connection).await?;
        close_release_reader(index, connection).await;
        Ok(released)
    })
    .await
    .map_err(|_| "character release recheck deadline")?
}

async fn wait_fixture_released(
    clients: &SeamClients<'_>,
    index: usize,
) -> Result<(), ReleaseError> {
    // Existing loss qualification allows 60s for detection and 100s for release.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(160);
    verdict::Harness::global().bounded_wait(deadline, "fixture-release");
    let mut connection =
        tokio::time::timeout_at(deadline, sqlx::PgConnection::connect(clients.url))
            .await
            .map_err(|_| {
                ReleaseError::Unreadable("character release database connect deadline".into())
            })?
            .map_err(|error| ReleaseError::Unreadable(error.into()))?;
    let released = wait_release(deadline, async || {
        fixture_released(clients, index, &mut connection).await
    })
    .await;
    if let Err(error) = released {
        if !matches!(error, ReleaseError::Unreleased(_)) {
            return Err(error);
        }
        report_unreleased_character(clients, index, &mut connection).await;
        // A character whose client closed in a fight stays in the World while creatures keep
        // hitting it, so only its own player can end the fight.
        if let Err(left) = Box::pin(leave_open_fight(clients, index)).await {
            evidence(&format!("FIXTURE_RECOVERY account={index} left={left}"));
            return Err(error);
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        verdict::Harness::global().bounded_wait(deadline, "fixture-release");
        wait_release(deadline, async || {
            fixture_released(clients, index, &mut connection).await
        })
        .await?;
    }
    close_release_reader(index, connection).await;
    Ok(())
}

// Admit the held character again, walk it to a protection zone and log it out. A character
// that is held without a fight is a server defect: it keeps the release failure.
async fn leave_open_fight(clients: &SeamClients<'_>, index: usize) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(110);
    verdict::Harness::global().bounded_wait(deadline, "fixture-recovery");
    let mut client = tokio::time::timeout(
        Duration::from_secs(20),
        connect_character_once(clients, 0x5f, index),
    )
    .await
    .map_err(|_| "admission deadline")??;
    client.service_liveness(Duration::from_secs(1)).await?;
    let in_fight = client
        .session_mut()
        .combat_state()
        .is_some_and(|state| state.in_fight);
    evidence(&format!("FIXTURE_RECOVERY account={index} in_fight={in_fight}"));
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    tokio::time::timeout_at(
        deadline,
        full_row_s15b::retreat_and_logout(&mut client, world),
    )
    .await
    .map_err(|_| "retreat deadline")??;
    if in_fight {
        Ok(())
    } else {
        Err("held without a fight".into())
    }
}

// The release is already proven here; losing the reader changes nothing.
async fn close_release_reader(index: usize, connection: sqlx::PgConnection) {
    let closed = tokio::time::timeout(Duration::from_secs(2), connection.close()).await;
    if !matches!(closed, Ok(Ok(()))) {
        evidence(&format!(
            "e2e_row_release account={index} reader_close=failed released=true"
        ));
    }
}

// This bounded read runs only after the release wait has already failed. Its
// outcome is diagnostic: even a now-absent session cannot make the wait pass.
async fn report_unreleased_character(
    clients: &SeamClients<'_>,
    index: usize,
    connection: &mut sqlx::PgConnection,
) {
    let snapshot = tokio::time::timeout(
        Duration::from_secs(2),
        sqlx::query_scalar::<_, serde_json::Value>(
            "SELECT jsonb_build_object( \
             'state',session_state, \
             'transport_present',current_transport_ref IS NOT NULL, \
             'control_loss_epoch',control_loss_epoch, \
             'grace_deadline',original_grace_deadline, \
             'grace_expired',original_grace_deadline<=floor(extract(epoch FROM clock_timestamp()))::bigint, \
             'connection_generation',current_generation, \
             'lease_generation',character_lease_generation, \
             'scope_generation',scope_ownership_generation) \
             FROM game_durability_reconnect_sessions \
             WHERE world_id=encode($1,'hex')::uuid AND session_state<>3 \
             AND (account_id=$2::text::uuid OR character_id=encode($3,'hex')::uuid) \
             ORDER BY (character_id=encode($3,'hex')::uuid) DESC,game_session_id LIMIT 1",
        )
        .bind(clients.world.as_slice())
        .bind(&clients.accounts[index])
        .bind(clients.characters[index].as_slice())
        .fetch_optional(connection),
    )
    .await;
    match snapshot {
        Ok(Ok(Some(fields))) => eprintln!(
            "SEAM_EVIDENCE character_release_timeout fixture_index={index} diagnostic=snapshot fields={fields}"
        ),
        Ok(Ok(None)) => eprintln!(
            "SEAM_EVIDENCE character_release_timeout fixture_index={index} diagnostic=absent"
        ),
        Ok(Err(_)) => eprintln!(
            "SEAM_EVIDENCE character_release_timeout fixture_index={index} diagnostic=unavailable"
        ),
        Err(_) => eprintln!(
            "SEAM_EVIDENCE character_release_timeout fixture_index={index} diagnostic=timeout"
        ),
    }
}

async fn wait_release(
    deadline: tokio::time::Instant,
    mut released: impl AsyncFnMut() -> TestResult<bool>,
) -> Result<(), ReleaseError> {
    let mut held = false;
    loop {
        let asked = tokio::time::Instant::now();
        match tokio::time::timeout_at(deadline, released()).await {
            Ok(Ok(true)) => return Ok(()),
            Ok(Ok(false)) => held = true,
            Ok(Err(error)) => return Err(ReleaseError::Unreadable(error)),
            // The deadline may cut off an ordinary read; one that has been silent for longer
            // than a recheck may take says nothing about the character.
            Err(_) if !held || asked.elapsed() >= RELEASE_READ_LIMIT => {
                return Err(ReleaseError::Unreadable(
                    "character release read did not answer".into(),
                ));
            }
            Err(_) => {}
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(ReleaseError::Unreleased(
                "previous journey character was not terminally released after loss/grace".into(),
            ));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[cfg(test)]
mod character_release_tests {
    use super::*;

    #[test]
    fn character_release_waits_through_active_loss_and_grace() -> TestResult {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let started = tokio::time::Instant::now();
                let mut states = [2, 1, 1, 3].into_iter();
                wait_release(started + Duration::from_secs(5), async || {
                    Ok(states.next() == Some(3))
                })
                .await
                .map_err(|_| "terminal release was not observed")?;
                assert!(started.elapsed() >= Duration::from_millis(300));
                assert_eq!(states.next(), None);
                Ok(())
            })
    }

    #[test]
    fn character_release_never_qualifies_a_live_or_unreadable_session() -> TestResult {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let deadline = tokio::time::Instant::now() + Duration::from_millis(10);
                assert!(matches!(
                    wait_release(deadline, async || Ok(false)).await,
                    Err(ReleaseError::Unreleased(_))
                ));
                let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
                assert!(matches!(
                    wait_release(deadline, async || Err("session read failed".into())).await,
                    Err(ReleaseError::Unreadable(_))
                ));
                let deadline = tokio::time::Instant::now() + Duration::from_millis(10);
                assert!(matches!(
                    wait_release(deadline, async || std::future::pending().await).await,
                    Err(ReleaseError::Unreadable(_))
                ));
                Ok(())
            })
    }
}
