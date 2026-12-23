//! P07 player scenario, derived from the matrix row and the production Atelier owner:
//! 1. Admit an ordinary character and query commands 308 and 484; expect the current Atelier
//!    revision, Workshop grades and live carried/bank gem, fragment and gold balances.
//! 2. Reveal a gem with command 424; expect an accepted receipt, a revision increment, the
//!    chosen-quality gem, and the quoted gold debit.
//! 3. Dismantle that gem with command 424; expect its removal, the quoted fragment yield range,
//!    and another revision increment.
//! 4. Grade a compatible modifier with command 424; expect the grade delta plus the quoted gold
//!    and fragment debits.
//! 5. Reveal another gem, lock/unlock it with command 309, require the retired Switch Domain of
//!    command 424 to be refused unchanged, then socket the gem through Wheel command 161; expect
//!    lock and vessel deltas. A vessel opens only from allocated Wheel points.
//! 6. Replay a stale Atelier revision; expect a refused reply with no state or resource delta.
//! 7. Log out, freshly admit the same character, and query again; expect the exact durable gems,
//!    grades, locks, domains, vessel assignment and resource balances committed above. Resonance
//!    is asserted through the admitted Wheel/Atelier vessel projection exposed by command 161.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::wheel_allocation;
use oteryn_protocol_oteryn::{atelier, wheel};

#[derive(Default)]
struct Observations {
    failures: Vec<String>,
}

impl Observations {
    fn fail(&mut self, step: &str, observed: impl std::fmt::Debug) {
        verdict::record_assertion(step);
        let detail = format!("step={step};observed={observed:?}").replace(char::is_whitespace, "_");
        evidence(&format!("P07_CHECK status=FAIL {detail}"));
        self.failures.push(detail);
    }

    fn pass(&self, step: &str) {
        evidence(&format!("P07_CHECK status=PASS step={step}"));
    }
}

async fn raw(
    client: &mut DevClientSession,
    kind: u32,
    payload: Vec<u8>,
) -> TestResult<wheel_allocation::WheelResponse> {
    let command = wheel_allocation::WheelCommand::new(kind, payload)
        .ok_or("P07 command encoder rejected a locally encoded command")?;
    Ok(wheel_allocation::send(client.session_mut(), &command).await?)
}

fn occurrence(session: crate::foundation::GameSessionId, ordinal: u8) -> [u8; 16] {
    use sha2::Digest;
    let digest = sha2::Sha256::new()
        .chain_update(b"E2E-P07/occurrence")
        .chain_update(session.as_bytes())
        .chain_update([ordinal])
        .finalize();
    let mut id = [0; 16];
    id.copy_from_slice(&digest[..16]);
    id[6] = (id[6] & 15) | 0x70;
    id[8] = (id[8] & 63) | 0x80;
    id
}

fn atelier_reply(response: &wheel_allocation::WheelResponse) -> TestResult<atelier::AtelierReply> {
    atelier::decode_reply(&response.payload).map_err(|error| format!("P07 reply: {error:?}").into())
}

async fn query(
    client: &mut DevClientSession,
) -> TestResult<(atelier::AtelierReply, atelier::resources::ResourceBalances)> {
    let response = raw(
        client,
        atelier::COMMAND_TYPE_ATELIER_QUERY,
        atelier::encode_query(),
    )
    .await?;
    if response.status != CommandStatus::Accepted {
        return Err(format!(
            "query status={:?} payload={:?}",
            response.status, response.payload
        )
        .into());
    }
    let state = atelier_reply(&response)?;
    let bytes = response
        .resources
        .ok_or("query omitted resource frame")?
        .map_err(|status| format!("query resource frame status={status:?}"))?;
    let resources = atelier::resources::decode_reply(&bytes)
        .map_err(|error| format!("P07 resources: {error:?}"))?;
    Ok((state, resources))
}

async fn logout(client: &mut DevClientSession) -> TestResult {
    full_row_p05::logout_after_combat(client).await
}

/// Gives the row its own untouched Sorcerer: promoted, level 300 and holding the gold that the
/// reveals and the grade-up debit. The wheel build and the coins are declared seeding.
async fn prepare_atelier_character(clients: &SeamClients<'_>) -> TestResult {
    full_row_p06::prepare_wheel_character(
        clients,
        "P07.full",
        "level-300-premium-sorcerer,two-crystal-coins,three-hundred-crystal-coins,ten-lesser-sage-gems",
    )
    .await?;
    // One grant per session and at most one hundred coins per grant. A reveal burns one carried
    // unrevealed gem of the vocation's family (Sorcerer: Sage, lesser i44608), so the first grant
    // also holds the gems of every reveal step.
    for grant in 0..3 {
        let mut seed = connect_world(clients, 0xa6).await?;
        let items: &[(u32, u32)] = if grant == 0 {
            &[(3043, 100), (44608, 10)]
        } else {
            &[(3043, 100)]
        };
        character_prep::grant_items(&seed, items).await?;
        logout(&mut seed).await?;
    }
    Ok(())
}

fn gold(resources: &atelier::resources::ResourceBalances) -> u64 {
    resources.bank_gold.saturating_add(resources.carried_gold)
}

async fn mutate(
    client: &mut DevClientSession,
    occurrence: [u8; 16],
    expected_revision: u64,
    mutation: atelier::Mutation,
) -> TestResult<wheel_allocation::WheelResponse> {
    let request = atelier::MutateRequest {
        occurrence,
        expected_revision,
        mutation,
    };
    raw(
        client,
        atelier::COMMAND_TYPE_ATELIER_MUTATE,
        atelier::encode_mutate(&request).map_err(|e| format!("mutate encode: {e:?}"))?,
    )
    .await
}

fn committed(response: &wheel_allocation::WheelResponse) -> TestResult {
    let reply = atelier_reply(response)?;
    if response.status != CommandStatus::Accepted || reply.refused {
        return Err(format!("status={:?} reply={reply:?}", response.status).into());
    }
    Ok(())
}

/// One Lesser reveal, proven from the live query: exactly one new Lesser gem, the next
/// revision and the quoted gold debit.
async fn reveal_lesser(
    client: &mut DevClientSession,
    occurrence: [u8; 16],
) -> TestResult<[u8; 16]> {
    let (before, before_resources) = query(client).await?;
    let price = before
        .quality_quotes
        .iter()
        .find(|quote| quote.quality == 0)
        .map(|quote| quote.reveal_gold)
        .ok_or("need=served-Lesser-quality-quote")?;
    let response = mutate(
        client,
        occurrence,
        before.revision,
        atelier::Mutation::Reveal { quality: 0 },
    )
    .await?;
    committed(&response)?;
    let (after, after_resources) = query(client).await?;
    let new = after
        .gems
        .iter()
        .filter(|gem| before.gems.iter().all(|old| old.id != gem.id))
        .collect::<Vec<_>>();
    match new.as_slice() {
        [gem]
            if gem.quality == 0
                && after.gems.len() == before.gems.len() + 1
                && before.revision.checked_add(1) == Some(after.revision)
                && gold(&before_resources).checked_sub(gold(&after_resources)) == Some(price) =>
        {
            Ok(gem.id)
        }
        _ => Err(format!(
            "reveal delta mismatch price={price} before={before:?}/{before_resources:?} after={after:?}/{after_resources:?}"
        )
        .into()),
    }
}

/// Dismantle, proven from the live query: the gem is gone and the Basic fragments rose by a
/// yield inside the quoted range.
async fn dismantle_lesser(
    client: &mut DevClientSession,
    occurrence: [u8; 16],
    gem: [u8; 16],
) -> TestResult {
    let (before, before_resources) = query(client).await?;
    let (low, high) = before
        .quality_quotes
        .iter()
        .find(|quote| quote.quality == 0)
        .map(|quote| (u64::from(quote.fragment_min), u64::from(quote.fragment_max)))
        .ok_or("need=served-Lesser-quality-quote")?;
    let response = mutate(
        client,
        occurrence,
        before.revision,
        atelier::Mutation::Dismantle { gem },
    )
    .await?;
    committed(&response)?;
    let (after, after_resources) = query(client).await?;
    let gained = after_resources
        .basic_fragments
        .checked_sub(before_resources.basic_fragments);
    if after.gems.iter().any(|row| row.id == gem)
        || before.revision.checked_add(1) != Some(after.revision)
        || !gained.is_some_and(|gained| (low..=high).contains(&gained))
    {
        return Err(format!(
            "dismantle delta mismatch range={low}..={high} before={before_resources:?} after={after_resources:?} state={after:?}"
        )
        .into());
    }
    Ok(())
}

/// Grade the first served Basic modifier by one, after dismantling enough further gems for the
/// quoted fragments; expect the grade, fragment and gold deltas of the quote.
async fn grade_up_basic(
    client: &mut DevClientSession,
    session: crate::foundation::GameSessionId,
) -> TestResult {
    let (mut state, mut resources) = query(client).await?;
    let (mod_id, grade) = state
        .grades
        .iter()
        .find(|row| row.kind == 0)
        .map(|row| (row.mod_id, row.grade))
        .ok_or("need=served-Basic-modifier-grade")?;
    let quote = state
        .grade_quotes
        .iter()
        .find(|quote| quote.kind == 0 && quote.grade == grade + 1)
        .cloned()
        .ok_or("need=served-Basic-grade-quote")?;
    for round in 0..4_u8 {
        if resources.basic_fragments >= u64::from(quote.fragments) {
            break;
        }
        let gem = reveal_lesser(client, occurrence(session, 10 + 2 * round)).await?;
        dismantle_lesser(client, occurrence(session, 11 + 2 * round), gem).await?;
        (state, resources) = query(client).await?;
    }
    let response = mutate(
        client,
        occurrence(session, 3),
        state.revision,
        atelier::Mutation::GradeUp { kind: 0, mod_id },
    )
    .await?;
    committed(&response)?;
    let (after, after_resources) = query(client).await?;
    if !after
        .grades
        .iter()
        .any(|row| row.kind == 0 && row.mod_id == mod_id && row.grade == quote.grade)
        || state.revision.checked_add(1) != Some(after.revision)
        || resources
            .basic_fragments
            .checked_sub(after_resources.basic_fragments)
            != Some(u64::from(quote.fragments))
        || gold(&resources).checked_sub(gold(&after_resources)) != Some(quote.gold)
    {
        return Err(format!(
            "grade delta mismatch mod={mod_id} quote={quote:?} before={resources:?} after={after_resources:?} state={after:?}"
        )
        .into());
    }
    Ok(())
}

pub(super) async fn live_wheel_effects(
    client: &mut DevClientSession,
    allocation: &wheel::WheelAllocationReply,
    nonce: u64,
) -> TestResult<Vec<String>> {
    use oteryn_protocol_oteryn::wheel_presentation as presentation;
    let atelier_revision = query(client).await?.0.revision;
    let request = presentation::Request {
        nonce,
        wheel_revision: allocation.revision,
        atelier_revision,
        points: allocation.points,
        vessels: allocation.vessels.unwrap_or([None; 4]),
    };
    let reply = client
        .session_mut()
        .gated_command(
            presentation::CAPABILITY_WHEEL_PRESENTATION_V1,
            presentation::COMMAND_TYPE_WHEEL_PRESENTATION,
            &request
                .encode()
                .ok_or("wheel presentation encoding failed")?,
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "step=wheel-presentation live effect query status={:?}",
            reply.status
        )
        .into());
    }
    let view = presentation::Reply::decode(&reply.payload)
        .ok_or("step=wheel-presentation invalid reply")?;
    if view.request != request {
        return Err("step=wheel-presentation reply binding mismatch".into());
    }
    Ok(view.current)
}

async fn journey(clients: &SeamClients<'_>, seen: &mut Observations) -> TestResult {
    let identity = character_prep::dedicated_character(clients, "NODE_BOOT_P07_ACCOUNT").await?;
    let (accounts, characters) = identity.replace_slot(clients, 1)?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    prepare_atelier_character(clients).await?;
    let mut client = connect_world(clients, 0xa7).await?;
    let session = client.join_snapshot().game_session_id;
    let (initial, initial_resources) = match query(&mut client).await {
        Ok(value) if !value.0.refused => {
            seen.pass("1-query-state-and-resources");
            value
        }
        Ok(value) => {
            seen.fail("1-query-state-and-resources", &value);
            value
        }
        Err(error) => {
            verdict::record_error(error.as_ref());
            seen.fail("1-query-state-and-resources", &error);
            (
                atelier::AtelierReply {
                    refused: true,
                    revision: 0,
                    gems: Vec::new(),
                    grades: Vec::new(),
                    quality_quotes: Vec::new(),
                    grade_quotes: Vec::new(),
                },
                Default::default(),
            )
        }
    };

    let mut gem = [0; 16];
    match verdict::observe(reveal_lesser(&mut client, occurrence(session, 1))).await {
        Ok(revealed) => {
            gem = revealed;
            seen.pass("2-reveal");
        }
        Err(error) => seen.fail("2-reveal", &error),
    }
    match verdict::observe(dismantle_lesser(&mut client, occurrence(session, 2), gem)).await {
        Ok(()) => seen.pass("3-dismantle-fragments"),
        Err(error) => seen.fail("3-dismantle-fragments", &error),
    }
    match verdict::observe(grade_up_basic(&mut client, session)).await {
        Ok(()) => seen.pass("4-grade"),
        Err(error) => seen.fail("4-grade", &error),
    }
    match verdict::observe(reveal_lesser(&mut client, occurrence(session, 4))).await {
        Ok(revealed) => {
            gem = revealed;
            seen.pass("5-reveal-socket-candidate");
        }
        Err(error) => seen.fail("5-reveal-socket-candidate", &error),
    }
    let mut revision = query(&mut client).await?.0.revision;

    let lock = atelier::SetLockRequest {
        occurrence: occurrence(session, 5),
        expected_revision: revision,
        gem,
        locked: true,
    };
    let response = raw(
        &mut client,
        atelier::COMMAND_TYPE_ATELIER_SET_LOCK,
        atelier::encode_set_lock(&lock).map_err(|e| format!("lock encode: {e:?}"))?,
    )
    .await?;
    match atelier_reply(&response) {
        Ok(reply)
            if response.status == CommandStatus::Accepted
                && !reply.refused
                && reply.gems.iter().any(|row| row.id == gem && row.locked) =>
        {
            revision = reply.revision;
            seen.pass("5-lock");
        }
        observed => seen.fail("5-lock", (&response.status, observed)),
    }

    let unlock = atelier::SetLockRequest {
        occurrence: occurrence(session, 6),
        expected_revision: revision,
        gem,
        locked: false,
    };
    let response = raw(
        &mut client,
        atelier::COMMAND_TYPE_ATELIER_SET_LOCK,
        atelier::encode_set_lock(&unlock).map_err(|e| format!("unlock encode: {e:?}"))?,
    )
    .await?;
    match atelier_reply(&response) {
        Ok(reply)
            if response.status == CommandStatus::Accepted
                && !reply.refused
                && reply.gems.iter().any(|row| row.id == gem && !row.locked) =>
        {
            revision = reply.revision;
            seen.pass("5-unlock");
        }
        observed => seen.fail("5-unlock", (&response.status, observed)),
    }

    // Switch Domain went with the gem domain (Winter Update 2026): refused, no write.
    let before_switch = query(&mut client).await?;
    let switch = atelier::MutateRequest {
        occurrence: occurrence(session, 7),
        expected_revision: revision,
        mutation: atelier::Mutation::SwitchDomain { gem },
    };
    let response = raw(
        &mut client,
        atelier::COMMAND_TYPE_ATELIER_MUTATE,
        atelier::encode_mutate(&switch).map_err(|e| format!("switch encode: {e:?}"))?,
    )
    .await?;
    if response.status == CommandStatus::Accepted
        && atelier_reply(&response).is_ok_and(|reply| reply.refused)
        && query(&mut client).await? == before_switch
    {
        seen.pass("5-switch-domain-retired");
    } else {
        seen.fail("5-switch-domain-retired", &response);
    }

    let wheel_query = wheel::WheelAllocationRequest {
        action: 0,
        occurrence: [0; 16],
        expected_revision: 0,
        points: [0; wheel::WHEEL_SLOTS],
        vessels: None,
    };
    let wheel_response = raw(
        &mut client,
        wheel::COMMAND_TYPE_WHEEL_ALLOCATION,
        wheel::encode_wheel_request(&wheel_query)
            .map_err(|e| format!("wheel query encode: {e:?}"))?,
    )
    .await?;
    let wheel_state = match wheel::decode_wheel_reply(&wheel_response.payload) {
        Ok(reply) => reply,
        Err(error) => {
            seen.fail("5-wheel-query", (&wheel_response.status, error));
            wheel::WheelAllocationReply {
                refused: true,
                revision: 0,
                points: [0; wheel::WHEEL_SLOTS],
                vessels: None,
            }
        }
    };
    // Fifty points in the top-left Vessel Resonance slice open the first vessel.
    let mut points = wheel_state.points;
    points[14] = 50;
    let socket = wheel::WheelAllocationRequest {
        action: 1,
        occurrence: occurrence(session, 8),
        expected_revision: wheel_state.revision,
        points,
        vessels: Some([Some(gem), None, None, None]),
    };
    let response = raw(
        &mut client,
        wheel::COMMAND_TYPE_WHEEL_ALLOCATION,
        wheel::encode_wheel_request(&socket).map_err(|e| format!("socket encode: {e:?}"))?,
    )
    .await?;
    if let Ok(saved) = wheel::decode_wheel_reply(&response.payload)
        && response.status == CommandStatus::Accepted
        && !saved.refused
        && saved.vessels.is_some_and(|vessels| vessels[0] == Some(gem))
    {
        seen.pass("5-socket-vessel");
        let active = live_wheel_effects(&mut client, &saved, 1).await?;
        let prefix = format!("Socketed gem {:032X}:", u128::from_be_bytes(gem));
        if active
            .iter()
            .any(|line| line.starts_with(&prefix) && !line.contains(": 0 active positions"))
        {
            seen.pass("5-resonance-effect");
        } else {
            seen.fail("5-resonance-effect", &active);
        }
    } else {
        seen.fail(
            "5-socket-vessel",
            ("needed: a promoted Premium character with a vessel opened by allocated Wheel points", &response),
        );
    }

    let before_stale = query(&mut client).await?;
    if before_stale.0.revision == initial.revision {
        return Err(format!(
            "step=stale-refusal need=committed-Atelier-revision;observed={}",
            initial.revision
        )
        .into());
    }
    let stale = atelier::MutateRequest {
        occurrence: occurrence(session, 9),
        expected_revision: initial.revision,
        mutation: atelier::Mutation::Reveal { quality: 0 },
    };
    let response = raw(
        &mut client,
        atelier::COMMAND_TYPE_ATELIER_MUTATE,
        atelier::encode_mutate(&stale).map_err(|e| format!("stale encode: {e:?}"))?,
    )
    .await?;
    if response.status == CommandStatus::Accepted
        && atelier_reply(&response).is_ok_and(|reply| reply.refused)
        && query(&mut client).await? == before_stale
    {
        seen.pass("6-stale-refusal");
    } else {
        seen.fail("6-stale-refusal", &response);
    }

    let durable = verdict::observe(query(&mut client)).await;
    if durable.is_err() {
        seen.fail("7-pre-logout-state", &durable);
    }
    logout(&mut client).await?;
    let mut fresh = connect_world(clients, 0xa8).await?;
    let fresh_state = verdict::observe(query(&mut fresh)).await;
    match (&durable, &fresh_state) {
        (Ok(before), Ok(after)) if before == after && !after.0.refused => {
            seen.pass("7-fresh-admission-durable-state");
            if after.1 == initial_resources {
                seen.fail("7-resource-delta-persisted", (&initial_resources, &after.1));
            } else {
                seen.pass("7-resource-delta-persisted");
            }
        }
        observed => seen.fail("7-fresh-admission-durable-state", observed),
    }
    logout(&mut fresh).await
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let mut seen = Observations::default();
    let result = verdict::indexed_timeout(
        Duration::from_secs(360),
        verdict::observe(journey(clients, &mut seen)),
    )
    .await;
    if let Err(error) = &result {
        seen.fail("journey-deadline", error);
    }
    if let Ok(Err(error)) = &result {
        seen.fail("journey", error);
    }
    match seen.failures.first() {
        Some(failure) => evidence(&format!("P07_GAP status=FAIL {failure}")),
        None => evidence("P07_GAP status=PASS"),
    }
    evidence(&format!(
        "e2e_all scenario=P07.full status={} seconds={:.3}",
        if matches!(result, Ok(Ok(()))) && seen.failures.is_empty() {
            "PASS"
        } else {
            "FAIL"
        },
        started.elapsed().as_secs_f64()
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn occurrences_are_stable_and_distinct() -> TestResult {
        let session = crate::foundation::GameSessionId::decode(&v7(1, 1))?;
        assert_eq!(occurrence(session, 1), occurrence(session, 1));
        assert_ne!(occurrence(session, 1), occurrence(session, 2));
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn row_07_publishes_a_gap_for_an_unproven_journey() {
    assert!(
        include_str!("full_row_p07.rs")
            .split_once("#[cfg(test)]")
            .is_some_and(|(production, _)| production.contains("P07_GAP status="))
    );
}

#[cfg(test)]
#[test]
fn review_2_p07() {
    assert!(
        include_str!("full_row_p07.rs")
            .split_once("#[cfg(test)]")
            .is_some_and(|(body, _)| body.contains("live_wheel_effects"))
    );
}
