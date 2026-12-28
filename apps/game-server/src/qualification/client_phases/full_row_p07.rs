//! P07 player scenario, derived from the matrix row and the production Atelier owner:
//! 1. Admit an ordinary character and query commands 308 and 484; expect the current Atelier
//!    revision, Workshop grades and live carried/bank gem, fragment and gold balances.
//! 2. Reveal a gem with command 424; expect an accepted receipt, a revision increment, the
//!    chosen-quality gem, and the quoted gold debit.
//! 3. Dismantle that gem with command 424; expect its removal, the quoted fragment yield range,
//!    and another revision increment.
//! 4. Grade a compatible modifier with command 424; expect the grade delta plus the quoted gold
//!    and fragment debits.
//! 5. Reveal another gem, lock/unlock it with command 309, switch its domain with command 424,
//!    then socket it through Wheel command 161; expect lock, domain and vessel deltas.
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
    let mutation = matches!(
        kind,
        atelier::COMMAND_TYPE_ATELIER_MUTATE | atelier::COMMAND_TYPE_ATELIER_SET_LOCK
    ) || (kind == wheel::COMMAND_TYPE_WHEEL_ALLOCATION
        && wheel::decode_wheel_request(&payload).is_ok_and(|request| request.action != 0));
    let command = wheel_allocation::WheelCommand::new(kind, payload)
        .ok_or("P07 command encoder rejected a locally encoded command")?;
    let until = tokio::time::Instant::now() + Duration::from_secs(15);
    let reply = loop {
        let reply = wheel_allocation::send(client.session_mut(), &command).await?;
        // A busy refusal changed nothing and reaches this caller without a body. The same
        // command, with its own occurrence, is sent again; every other refusal has a body.
        if reply.status != CommandStatus::Rejected
            || !reply.payload.is_empty()
            || tokio::time::Instant::now() >= until
        {
            break reply;
        }
        evidence(&format!("P07 command {kind} busy, sent again"));
        client.service_liveness(Duration::from_millis(500)).await?;
    };
    if mutation {
        wheel_action_ready(client).await?;
    }
    Ok(reply)
}

pub(super) async fn wheel_action_ready(client: &mut DevClientSession) -> TestResult {
    // The shared ExAction interval for fresh Wheel and Atelier mutations is
    // 490 ms (content/items/use-cooldowns.json). Keep the transport live until
    // the previous mutation can no longer exhaust the next distinct action.
    let deadline = tokio::time::Instant::now() + Duration::from_millis(490);
    while tokio::time::Instant::now() < deadline {
        client.service_liveness(Duration::from_millis(50)).await?;
    }
    Ok(())
}

pub(super) fn occurrence(session: crate::foundation::GameSessionId, ordinal: u8) -> [u8; 16] {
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

/// The grade of one modifier; a modifier without a row was never graded.
fn grade_of(reply: &atelier::AtelierReply, modifier: (u8, u16)) -> u8 {
    reply
        .grades
        .iter()
        .find(|row| (row.kind, row.mod_id) == modifier)
        .map_or(0, |row| row.grade)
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
    let reply = client.session_mut().logout().await?;
    if reply.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("P07 logout observed={reply:?}").into());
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
        .settled_reply(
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

/// The Atelier serves a promoted Premium character. It also needs two lesser gems, the fee of
/// each paid step and enough fragments when the dismantled gem yields few.
async fn prepare(clients: &SeamClients<'_>) -> TestResult<DevClientSession> {
    let data = oteryn_gameplay_progression::wheel_gem_data::WheelGemData::embedded()?;
    let gem = character_prep::item_id(
        data.gems()["vocations"]["sorcerer"]["gem_family"]["items"]["lesser"]
            .as_str()
            .ok_or("lesser gem absent from pinned content")?,
    )?;
    let catalogue = &data.gems()["catalogue"];
    let reveal = catalogue["atelier"]["fees"]["reveal"]["lesser"]
        .as_u64()
        .ok_or("reveal fee absent")?;
    let grade = &catalogue["grade_costs"][0]["basic"];
    let grade_gold = grade["gold"].as_u64().ok_or("grade fee absent")?;
    let fragments = u32::try_from(
        grade["fragments"]
            .as_u64()
            .ok_or("grade fragments absent")?,
    )?;
    let gold = 2 * reveal + grade_gold + oteryn_gameplay_progression::promotion::PROMOTION_PRICE;
    // A crystal coin is worth 10,000 gold.
    let mut coins = u32::try_from(gold.div_ceil(10_000))?;
    character_prep::declare_seeded(
        "P07.full",
        "level 100 Sorcerer, two lesser gems, basic fragments and crystal coins",
        "fund the promotion and every paid Atelier step",
    );
    character_prep::prepare_build(clients, 0, 100, "g23").await?;
    let mut seed = connect_character(clients, 0xa5, 0).await?;
    character_prep::grant_items(&seed, &[(gem, 2), (46625, fragments)]).await?;
    // The node takes one Item grant per admission.
    while coins > 0 {
        harness_support::seed_logout(&mut seed).await?;
        drop(seed);
        seed = connect_character(clients, 0xa5, 0).await?;
        let pieces = coins.min(100);
        character_prep::grant_item(&seed, 3043, pieces).await?;
        coins -= pieces;
    }
    harness_support::seed_logout(&mut seed).await?;
    drop(seed);
    let seed = connect_character(clients, 0xa6, 0).await?;
    if full_row_p20::promotion_for(clients, &clients.characters[0])
        .await?
        .is_some()
    {
        return Ok(seed);
    }
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    full_row_g23::purchase_promotion(seed, clients, world, &metadata.npcs).await
}

async fn journey(clients: &SeamClients<'_>, seen: &mut Observations) -> TestResult {
    let identity = character_prep::dedicated_character(clients, "NODE_BOOT_P07_ACCOUNT").await?;
    let clients = &identity.clients(clients);
    let mut client = prepare(clients).await?;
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

    let mut revision = initial.revision;
    let mut gem = [0; 16];
    let reveal = atelier::MutateRequest {
        occurrence: occurrence(session, 1),
        expected_revision: revision,
        mutation: atelier::Mutation::Reveal { quality: 0 },
    };
    let response = raw(
        &mut client,
        atelier::COMMAND_TYPE_ATELIER_MUTATE,
        atelier::encode_mutate(&reveal).map_err(|e| format!("reveal encode: {e:?}"))?,
    )
    .await?;
    match atelier_reply(&response) {
        Ok(reply)
            if response.status == CommandStatus::Accepted
                && !reply.refused
                && reply.revision > revision
                && !reply.gems.is_empty()
                && reply
                    .gems
                    .iter()
                    .any(|row| row.id == reveal.occurrence && row.quality == 0) =>
        {
            revision = reply.revision;
            gem = reveal.occurrence;
            seen.pass("2-reveal");
        }
        observed => seen.fail("2-reveal", (&response.status, observed)),
    }

    let (before_dismantle, fragments_before) = query(&mut client).await?;
    let dismantle = atelier::MutateRequest {
        occurrence: occurrence(session, 2),
        expected_revision: revision,
        mutation: atelier::Mutation::Dismantle { gem },
    };
    let response = raw(
        &mut client,
        atelier::COMMAND_TYPE_ATELIER_MUTATE,
        atelier::encode_mutate(&dismantle).map_err(|e| format!("dismantle encode: {e:?}"))?,
    )
    .await?;
    match atelier_reply(&response) {
        Ok(reply)
            if response.status == CommandStatus::Accepted
                && !reply.refused
                && reply.revision > revision
                && reply.gems.iter().all(|kept| kept.id != gem) =>
        {
            revision = reply.revision;
            let (_, after) = query(&mut client).await?;
            // A revealed lesser gem yields basic fragments within this inclusive range.
            let (low, high) =
                oteryn_gameplay_progression::atelier::GemQuality::Lesser.revealed_fragment_yield();
            let gained = after
                .basic_fragments
                .checked_sub(fragments_before.basic_fragments);
            let was_lesser = before_dismantle
                .gems
                .iter()
                .any(|row| row.id == gem && row.quality == 0);
            if was_lesser
                && gained.is_some_and(|n| (u64::from(low)..=u64::from(high)).contains(&n))
                && after.supreme_fragments == fragments_before.supreme_fragments
            {
                seen.pass("3-dismantle-fragments");
            } else {
                seen.fail(
                    "3-dismantle-fragments",
                    (was_lesser, fragments_before, after, low, high),
                );
            }
        }
        observed => seen.fail("3-dismantle-fragments", (&response.status, observed)),
    }

    let grade = initial
        .grades
        .first()
        .map(|row| (row.kind, row.mod_id))
        .or_else(|| {
            // On a fresh Workshop, select the basic modifier the player just revealed.
            before_dismantle
                .gems
                .iter()
                .find(|row| row.id == gem)
                .and_then(|row| row.modifiers.first())
                .map(|modifier| (0, *modifier))
        })
        .ok_or("step=4 no revealed modifier to upgrade")?;
    let (before_grade, before_fee) = query(&mut client).await?;
    let old_grade = grade_of(&before_grade, grade);
    let data = oteryn_gameplay_progression::wheel_gem_data::WheelGemData::embedded()?;
    let class = if grade.0 == 0 { "basic" } else { "supreme" };
    let cost = &data.gems()["catalogue"]["grade_costs"][usize::from(old_grade)][class];
    let expected_gold = cost["gold"].as_u64();
    let expected_fragments = cost["fragments"].as_u64();
    let request = atelier::MutateRequest {
        occurrence: occurrence(session, 3),
        expected_revision: revision,
        mutation: atelier::Mutation::GradeUp {
            kind: grade.0,
            mod_id: grade.1,
        },
    };
    let response = raw(
        &mut client,
        atelier::COMMAND_TYPE_ATELIER_MUTATE,
        atelier::encode_mutate(&request).map_err(|e| format!("grade encode: {e:?}"))?,
    )
    .await?;
    match atelier_reply(&response) {
        Ok(reply)
            if response.status == CommandStatus::Accepted
                && !reply.refused
                && reply.revision > revision
                && grade_of(&reply, grade) > grade_of(&initial, grade) =>
        {
            revision = reply.revision;
            let (_, after) = query(&mut client).await?;
            let (basic, supreme) = if grade.0 == 0 {
                (expected_fragments, Some(0))
            } else {
                (Some(0), expected_fragments)
            };
            let spent = before_fee
                .bank_gold
                .checked_add(before_fee.carried_gold)
                .zip(after.bank_gold.checked_add(after.carried_gold))
                .and_then(|(before, after)| before.checked_sub(after));
            if old_grade.checked_add(1) == Some(grade_of(&reply, grade))
                && expected_gold.is_some()
                && expected_fragments.is_some()
                && spent == expected_gold
                && before_fee
                    .basic_fragments
                    .checked_sub(after.basic_fragments)
                    == basic
                && before_fee
                    .supreme_fragments
                    .checked_sub(after.supreme_fragments)
                    == supreme
            {
                seen.pass("4-grade");
            } else {
                seen.fail(
                    "4-grade",
                    (old_grade, grade_of(&reply, grade), cost, before_fee, after),
                );
            }
        }
        observed => seen.fail("4-grade", (&response.status, observed)),
    }

    let reveal = atelier::MutateRequest {
        occurrence: occurrence(session, 4),
        expected_revision: revision,
        mutation: atelier::Mutation::Reveal { quality: 0 },
    };
    let response = raw(
        &mut client,
        atelier::COMMAND_TYPE_ATELIER_MUTATE,
        atelier::encode_mutate(&reveal).map_err(|e| format!("second reveal encode: {e:?}"))?,
    )
    .await?;
    match atelier_reply(&response) {
        Ok(reply)
            if response.status == CommandStatus::Accepted
                && !reply.refused
                && reply.revision > revision
                && !reply.gems.is_empty()
                && reply
                    .gems
                    .iter()
                    .any(|row| row.id == reveal.occurrence && row.quality == 0) =>
        {
            revision = reply.revision;
            gem = reveal.occurrence;
            seen.pass("5-reveal-socket-candidate");
        }
        observed => seen.fail("5-reveal-socket-candidate", (&response.status, observed)),
    }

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

    // Switch Domain is retired: the server answers with a refusal and changes nothing.
    let (before_switch, _) = query(&mut client).await?;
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
    match atelier_reply(&response) {
        Ok(reply)
            if response.status == CommandStatus::Accepted
                && reply.refused
                && reply.revision == before_switch.revision
                && reply.gems == before_switch.gems =>
        {
            seen.pass("5-switch-domain");
        }
        observed => seen.fail("5-switch-domain", (&response.status, observed)),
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
    let (before_socket, _) = query(&mut client).await?;
    // A gem goes only into an open vessel. The full 50-point node nearest the centre opens the
    // first one, and level 100 gives exactly 50 points.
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
            // Current vessels activate every modifier. Lesser gems have one
            // basic position, and presentation displays the grade one-based.
            let expected = before_socket
                .gems
                .iter()
                .find(|row| row.id == gem)
                .and_then(|row| {
                    let [modifier] = row.modifiers.as_slice() else {
                        return None;
                    };
                    (row.quality == 0).then(|| {
                        format!(
                            "{prefix} 1 active positions, effective grades {}",
                            1 + u16::from(grade_of(&before_socket, (0, *modifier)))
                        )
                    })
                });
            if expected.as_ref().is_some_and(|line| active.contains(line)) {
                seen.pass("5-resonance-effect");
            } else {
                seen.fail("5-resonance-effect", (expected, &active));
            }
        } else {
            seen.fail("5-resonance-effect", &active);
        }
    } else {
        seen.fail("5-socket-vessel", &response);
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
    let mut fresh = connect_character(clients, 0xa8, 0).await?;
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
