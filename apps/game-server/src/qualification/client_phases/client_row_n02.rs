//! N02 client replay capture: a real accepted Wheel allocation Save (and the current-state query
//! before it) for the named-build, export and import path. Client owner:
//! `apps/client/src/features/0148-wheel-allocation/presets.rs` over client-ui `settings.rs`.
//!
//! The Save writes the core slot, the replies are captured, then the original allocation is
//! restored so later rows start from the same Wheel.
use super::client_row_wheel::{
    WHEEL_QUERY, WheelCapture, capture_capabilities, connect_capture_session, readmit_if_needed,
    send_wheel,
};
use super::*;
use oteryn_dev_client::native_session::{Session, SessionError, SessionStream};
use oteryn_protocol_oteryn::wheel;

const CORE_SLOT: usize = 20;

fn capture(name: &str, bytes: &[u8]) -> TestResult {
    let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return Ok(());
    };
    std::fs::write(Path::new(&root).join(name), bytes)
        .map_err(|error| verdict::context(format!("could not capture {name}: {error}"), error))
}

fn save_request(occurrence: [u8; 16], revision: u64, points: [u16; 36]) -> TestResult<Vec<u8>> {
    Ok(wheel::encode_wheel_request(&wheel::WheelAllocationRequest {
        action: 1,
        occurrence,
        expected_revision: revision,
        points,
        vessels: None,
    })
    .map_err(|error| format!("save encoder: {error:?}"))?)
}

fn csv(points: &[u16; 36]) -> String {
    points
        .iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    // A Save needs a promoted Premium character above level 50; the shared character in slot 1
    // is neither, so this row uses the Wheel's own Premium account like P06.full does.
    let identity = character_prep::dedicated_character(clients, "NODE_BOOT_P06_ACCOUNT").await?;
    let (accounts, characters) = identity.replace_slot(clients, 1)?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    // A node that also ran P06.full has already promoted this character.
    if super::full_row_p20::promotion_for(clients, &characters[1])
        .await?
        .is_none()
    {
        super::full_row_p06::prepare_wheel_character(
            clients,
            "N02.client",
            "level-300-premium-sorcerer,two-crystal-coins",
        )
        .await?;
    }
    capture_journey(
        async |supported: &[u32]| connect_capture_session(clients, 0xad, supported).await,
        |session| session,
        &capture,
        &evidence,
    )
    .await
}

async fn capture_journey<C, S: SessionStream>(
    mut admit: impl AsyncFnMut(&[u32]) -> TestResult<C>,
    session_mut: impl Fn(&mut C) -> &mut Session<S>,
    capture: &impl Fn(&str, &[u8]) -> TestResult,
    diagnostic: &impl Fn(&str),
) -> TestResult<String> {
    let supported = capture_capabilities();
    let mut connect = async || admit(&supported).await;
    let frames = WheelCapture {
        row: "n02",
        write: capture,
        diagnostic,
    };
    let mut client = connect().await?;
    let session = session_mut(&mut client);
    if !session.is_selected(wheel::CAPABILITY_WHEEL_ALLOCATION_V1) {
        return Err("admission omitted Wheel capability 148".into());
    }
    let query = send_wheel(session, "query", WHEEL_QUERY).await?;
    let initial =
        wheel::decode_wheel_reply(&query).map_err(|error| format!("query receipt: {error:?}"))?;
    let (current, _) = frames.followups(session, "query", &query).await?;
    frames.resources(session, "query", true).await?;
    if initial.refused || current != initial {
        return Err(format!("query inconsistent: receipt={initial:?} current={current:?}").into());
    }
    let mut target = initial.points;
    target[CORE_SLOT] = if initial.points[CORE_SLOT] == 25 {
        0
    } else {
        25
    };
    client = readmit_if_needed(client, &session_mut, &mut connect).await?;
    let save = send_wheel(
        session_mut(&mut client),
        "save",
        &save_request(v7(0xad, 1), initial.revision, target)?,
    )
    .await?;
    let saved =
        wheel::decode_wheel_reply(&save).map_err(|error| format!("save receipt: {error:?}"))?;
    if saved.refused {
        return Err(format!("save was not accepted exactly: {saved:?}").into());
    }
    // Capturing the save is fallible. Keep its receipt so cleanup can use its revision.
    let captured: TestResult = async {
        let (current, _) = frames
            .followups(session_mut(&mut client), "save", &save)
            .await?;
        if initial.revision.checked_add(1) != Some(saved.revision)
            || saved.points != target
            || current != saved
        {
            return Err(format!("save inconsistent: receipt={saved:?} current={current:?}").into());
        }
        let resources = frames
            .resources(session_mut(&mut client), "save", true)
            .await;
        let expected = format!(
            "revision={}\npoints={}\nsaved_revision={}\nsaved_points={}\n",
            initial.revision,
            csv(&initial.points),
            saved.revision,
            csv(&saved.points)
        );
        let written = capture("n02-expected.txt", expected.as_bytes());
        resources.and(written)
    }
    .await;
    let restore: TestResult = async {
        let scope_changed = matches!(
            captured
                .as_ref()
                .err()
                .and_then(|error| error.downcast_ref::<SessionError>()),
            Some(SessionError::ScopeChanged | SessionError::ActivityScopeChanged)
        );
        let mut client = if scope_changed {
            drop(client);
            connect().await?
        } else {
            readmit_if_needed(client, &session_mut, &mut connect).await?
        };
        let session = session_mut(&mut client);
        let restored = send_wheel(
            session,
            "restore",
            &save_request(v7(0xad, 2), saved.revision, initial.points)?,
        )
        .await?;
        let restored = wheel::decode_wheel_reply(&restored)
            .map_err(|error| format!("restore receipt: {error:?}"))?;
        let current = send_wheel(session, "restore current Wheel", WHEEL_QUERY).await?;
        let current = wheel::decode_wheel_reply(&current)
            .map_err(|error| format!("restore current Wheel: {error:?}"))?;
        if restored.refused
            || saved.revision.checked_add(1) != Some(restored.revision)
            || restored.points != initial.points
            || restored.vessels != initial.vessels
            || current != restored
        {
            return Err(format!(
                "restore was not confirmed: receipt={restored:?} current={current:?}"
            )
            .into());
        }
        let auxiliary: TestResult = async {
            frames.atelier(session, "restore", false).await?;
            frames.resources(session, "restore", false).await?;
            Ok(())
        }
        .await;
        if session.is_usable() {
            let _ = session.logout().await;
        }
        auxiliary
    }
    .await;
    match (captured, restore) {
        (Err(error), Err(restore_error)) => {
            return Err(verdict::context(
                format!(
                    "save capture failed ({error}). Restore also reported an error ({restore_error})."
                ),
                error,
            ));
        }
        (Err(error), Ok(())) => return Err(error),
        (Ok(()), restore) => restore?,
    }
    Ok(format!(
        "revision={}->{}|core_slot={}->{}",
        initial.revision, saved.revision, initial.points[CORE_SLOT], saved.points[CORE_SLOT]
    ))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    // The query and save may each need up to 160s for release and 20s for admission.
    let budget = Duration::from_secs(120 + 2 * 180);
    match verdict::indexed_timeout(budget, verdict::observe(journey(clients))).await {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_all scenario=N02.client status=CAPTURED evidence={observed}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=N02.client status=FAIL evidence={}",
            error.to_string().replace(' ', "_")
        )),
        Err(_) => evidence("e2e_all scenario=N02.client status=FAIL evidence=timeout"),
    }
}

#[cfg(test)]
#[path = "client_row_wheel_tests.rs"]
mod tests;
