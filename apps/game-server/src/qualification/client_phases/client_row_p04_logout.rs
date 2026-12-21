use super::super::harness_support;
use super::{DevClientSession, TestResult, required, uuid_text};

type Release = (i32, bool, bool, bool, bool, bool);

const ACTIVE: Release = (2, true, true, false, true, true);

async fn release_snapshot(
    database: &mut sqlx::PgConnection,
    session: &[u8; 16],
    receipt_key: &[u8],
) -> TestResult<Release> {
    Ok(sqlx::query_as::<_, Release>(
        "SELECT s.session_state::int, s.current_transport_ref IS NOT NULL,
             s.control_loss_epoch IS NULL AND s.original_grace_deadline IS NULL,
             EXISTS(SELECT 1
              FROM game_durability_admission_lifecycle_receipts r WHERE r.operation_key=$2),
             EXISTS(SELECT 1 FROM game_durability_admission_character_guards c
                 WHERE c.character_id=s.character_id AND c.holder_game_session_id=s.game_session_id),
             EXISTS(SELECT 1 FROM game_durability_admission_account_guards a
                 WHERE a.account_id=s.account_id AND a.presence_character_id=s.character_id)
         FROM game_durability_reconnect_sessions s WHERE s.game_session_id=$1::uuid",
    )
    .bind(uuid_text(session))
    .bind(receipt_key)
    .fetch_one(database)
    .await?)
}

pub(super) async fn logout_released(
    client: &mut DevClientSession,
    database: &mut sqlx::PgConnection,
) -> TestResult {
    let session = client.join_snapshot().game_session_id;
    let mut receipt_key = b"claim-lifecycle-v1".to_vec();
    receipt_key.extend_from_slice(session.as_bytes());
    receipt_key.push(1);
    let before = release_snapshot(database, session.as_bytes(), &receipt_key).await?;
    if before != ACTIVE {
        return Err(format!("P04 logout did not start with an active lease: {before:?}").into());
    }
    let url = required("NODE_BOOT_DATABASE_URL")?;
    harness_support::asserted_logout_with(client, &url, async |ack| {
        let after = release_snapshot(database, session.as_bytes(), &receipt_key).await?;
        verify_release(after)?;
        let log = std::fs::read_to_string(required("NODE_BOOT_QUALIFICATION_LOG")?)?;
        logout_release_witness(
            &log,
            &uuid_text(session.as_bytes()),
            ack.command_id,
            ack.result_server_sequence,
        )
    })
    .await?;
    Ok(())
}

fn logout_release_witness(log: &str, session: &str, command: u64, sequence: u64) -> TestResult {
    fn field<'a>(line: &'a str, key: &str) -> Option<&'a str> {
        line.split_whitespace()
            .filter_map(|word| word.split_once('='))
            .find_map(|(name, value)| (name == key).then_some(value))
    }

    let mut matching = log.lines().filter(|line| {
        field(line, "event") == Some("qualification_logout_release")
            && field(line, "session") == Some(session)
            && field(line, "command_id").and_then(|id| id.parse().ok()) == Some(command)
    });
    let witness = matching
        .next()
        .ok_or("P04 missing logout release witness")?;
    if matching.next().is_some()
        || field(witness, "release_committed_ns")
            .and_then(|at| at.parse::<i128>().ok())
            .is_none()
        || field(witness, "result_server_sequence").and_then(|id| id.parse().ok()) != Some(sequence)
    {
        return Err("P04 invalid or duplicate logout release witness".into());
    }
    Ok(())
}

fn verify_release(after: Release) -> TestResult {
    if after != (3, false, true, true, false, false) {
        return Err(format!(
            "P04 accepted logout without committed orderly release on first observation: {after:?}"
        )
        .into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p04_logout_proof_requires_exact_release_witness() -> TestResult {
        let line = "event=qualification_logout_release session=session command_id=2 release_committed_ns=0 result_server_sequence=9";
        logout_release_witness(line, "session", 2, 9)?;
        assert!(logout_release_witness(line, "session", 2, 8).is_err());
        assert!(logout_release_witness(line, "other", 2, 9).is_err());
        assert!(logout_release_witness(line, "session", 3, 9).is_err());
        assert!(logout_release_witness(&format!("{line}\n{line}"), "session", 2, 9).is_err());
        assert!(
            logout_release_witness(&line.replace("_ns=0", "_ns=invalid"), "session", 2, 9).is_err()
        );
        Ok(())
    }

    #[test]
    fn p04_logout_rejects_active_loss_and_uncleared_guards() -> TestResult {
        verify_release((3, false, true, true, false, false))?;
        for wrong in [
            ACTIVE,
            (1, false, false, false, true, true),
            (3, false, false, true, false, false),
            (3, false, true, false, false, false),
            (3, false, true, true, true, false),
            (3, false, true, true, false, true),
        ] {
            assert!(verify_release(wrong).is_err());
        }
        Ok(())
    }
}
