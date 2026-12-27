//! Signed refusals of authenticated commands that were never admitted.

use super::*;
use crate::host_lifecycle::socket::verify_receipt;

/// Execute one command and return its refusal with the receipts it sent.
async fn refused(
    executor: &mut ExecutorState,
    authority: &TestAuthority,
    machine: &FakeMachine,
    wire: &[u8],
) -> Result<(HostError, Vec<HostReceipt>), WireError> {
    let mut sent = Vec::new();
    let outcome = executor
        .execute_emitting(wire, authority.context(), machine, |receipt| {
            sent.push(receipt.clone());
        })
        .await;
    match outcome {
        Err(Refusal::Host(error)) => Ok((error, sent)),
        outcome => Err(format!("expected a refusal: {outcome:?}").into()),
    }
}

fn resigned(
    authority: &TestAuthority,
    wire: &[u8],
    member: &str,
    value: serde_json::Value,
) -> Result<Vec<u8>, WireError> {
    let mut command = parse_json(wire)?;
    command[member] = value;
    command["signature"] = sign(&command, &authority.signer)?.into();
    Ok(serde_json::to_vec(&command)?)
}

#[tokio::test]
async fn a_refused_command_is_signed_and_never_admitted_later() -> Result<(), WireError> {
    let directory = TestDirectory::new()?;
    let mut executor = state(&directory.0, HostEnvironment::Test)?;
    let authority = TestAuthority::new()?;
    let machine = FakeMachine::default();
    let early = authority.command("status", 2, false)?;
    let (error, sent) = refused(&mut executor, &authority, &machine, &early).await?;
    assert_eq!(error, HostError::OutOfOrder);
    let [receipt] = sent.as_slice() else {
        return Err("expected one receipt".into());
    };
    assert_eq!(receipt.status, HostReceiptStatus::Rejected);
    assert_eq!(receipt.error, Some(HostError::OutOfOrder));
    assert_eq!(receipt.last_consumed_seq.map(|seq| seq.get()), Some(0));
    verify_receipt(
        &serde_json::to_vec(receipt)?,
        &serde_json::from_slice(&early)?,
        &executor.signer.key_id,
        &executor.signer.key.verifying_key(),
    )
    .map_err(|error| format!("{error:?}"))?;
    assert!(executor.journal.entries.is_empty());

    // The refusal consumed no sequence, and filling the gap does not revive it.
    let first = authority.command("status", 1, false)?;
    result(
        executor
            .execute(&first, authority.context(), &machine)
            .await,
    )?;
    drop(executor);
    let mut executor = state(&directory.0, HostEnvironment::Test)?;
    let (error, again) = refused(&mut executor, &authority, &machine, &early).await?;
    assert_eq!(error, HostError::OutOfOrder);
    assert_eq!(serde_json::to_value(again)?, serde_json::to_value(sent)?);
    let changed = resigned(&authority, &early, "dry_run", json!(true))?;
    assert_eq!(
        serde_json::to_value(
            refused(&mut executor, &authority, &machine, &changed)
                .await?
                .1
        )?,
        json!([])
    );

    // The number itself stays free for a new command.
    let next = resigned(&authority, &early, "command_id", json!("reissued"))?;
    result(executor.execute(&next, authority.context(), &machine).await)?;
    let stale = resigned(&authority, &early, "command_id", json!("stale"))?;
    let (error, sent) = refused(&mut executor, &authority, &machine, &stale).await?;
    assert_eq!(error, HostError::Replay);
    assert_eq!(
        sent[0].last_consumed_seq.map(|seq| seq.get()),
        Some(2),
        "a replay names the last consumed sequence"
    );
    Ok(())
}

#[tokio::test]
async fn a_refusal_that_may_pass_later_is_not_signed() -> Result<(), WireError> {
    let directory = TestDirectory::new()?;
    let mut executor = state(&directory.0, HostEnvironment::Test)?;
    let authority = TestAuthority::new()?;
    let machine = FakeMachine::default();
    let wire = authority.command("status", 1, false)?;
    let now = unix_now()?;
    let future = resigned(&authority, &wire, "expires_at", json!(now + 120))?;
    let future = resigned(&authority, &future, "not_before", json!(now + 60))?;
    let (error, sent) = refused(&mut executor, &authority, &machine, &future).await?;
    assert_eq!((error, sent.len()), (HostError::Expired, 0));

    let past = resigned(&authority, &wire, "not_before", json!(now - 60))?;
    let past = resigned(&authority, &past, "expires_at", json!(now - 1))?;
    let mut tampered = parse_json(&past)?;
    tampered["dry_run"] = json!(true);
    let tampered = serde_json::to_vec(&tampered)?;
    let (error, sent) = refused(&mut executor, &authority, &machine, &tampered).await?;
    assert_eq!((error, sent.len()), (HostError::BadSignature, 0));
    assert!(executor.journal.rejections.is_empty());
    let (error, sent) = refused(&mut executor, &authority, &machine, &past).await?;
    assert_eq!((error, sent.len()), (HostError::Expired, 1));
    Ok(())
}

#[tokio::test]
async fn kept_refusals_are_bounded_without_forgetting_a_live_one() -> Result<(), WireError> {
    let directory = TestDirectory::new()?;
    let mut executor = state(&directory.0, HostEnvironment::Test)?;
    let authority = TestAuthority::new()?;
    let machine = FakeMachine::default();
    let wire = authority.command("status", 9, false)?;
    refused(&mut executor, &authority, &machine, &wire).await?;
    let kept = executor.journal.rejections.pop().ok_or("no rejection")?;
    for _ in 0..256 {
        executor.journal.rejections.push(journal::Rejection {
            settled_at: kept.settled_at,
            receipt: kept.receipt.clone(),
        });
    }
    let other = resigned(&authority, &wire, "command_id", json!("other"))?;
    let (error, sent) = refused(&mut executor, &authority, &machine, &other).await?;
    assert_eq!((error, sent.len()), (HostError::OutOfOrder, 0));
    executor.journal.rejections[7].settled_at = 0;
    let (_, sent) = refused(&mut executor, &authority, &machine, &other).await?;
    assert_eq!(sent.len(), 1);
    assert_eq!(executor.journal.rejections.len(), 256);
    drop(executor);
    assert_eq!(
        state(&directory.0, HostEnvironment::Test)?
            .journal
            .rejections
            .len(),
        256
    );
    Ok(())
}
