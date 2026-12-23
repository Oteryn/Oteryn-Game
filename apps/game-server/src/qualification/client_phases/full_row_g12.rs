//! G12 weapon proficiency state and perks (capabilities 448 and 195, commands 732 and 378).
//! 1. Admit the node-boot character; read catalogue page 0 (command 660) and find the weapon.
//!    While the character is released, the row declares and seeds that weapon's proficiency
//!    experience at its first threshold, with the receipt chain a training write leaves.
//! 2. Admit again; the catalogue must show the experience. Query the state projection
//!    (command 732) and require the echoed definition.
//! 3. Select perk 0 of the unlocked first level (command 378): require the selection, a newer
//!    state revision and, after relog, the durable selection.
//!
//! Earning experience by kills is not what this row proves.

use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::weapon_proficiency_receipt as receipt;
use oteryn_protocol_oteryn::{weapon_proficiency as catalogue, weapon_proficiency_state as wire};

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(90), verdict::observe(journey(clients))).await;
    let (status, detail) = match result {
        Ok(Ok(())) => ("PASS", "proficiency-state-and-perk-selected".to_owned()),
        Ok(Err(error)) => ("FAIL", compact(&error.to_string())),
        Err(_) => ("FAIL", "step=journey-observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=G12.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn compact(value: &str) -> String {
    let joined = value.split_whitespace().collect::<Vec<_>>().join("-");
    joined.chars().take(400).collect()
}

fn gate(client: &DevClientSession, capability: u32) -> TestResult {
    if client.selected_capabilities().contains(&capability) {
        return Ok(());
    }
    Err(format!(
        "step=admit observed=capability-{capability}-not-selected needed=capability-{capability}-selected"
    )
    .into())
}

async fn send(
    client: &mut DevClientSession,
    capability: u32,
    command: u32,
    payload: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    gate(client, capability)?;
    let reply = client
        .session_mut()
        .gated_command(capability, command, payload)
        .await?;
    client.service_liveness(Duration::from_millis(50)).await?;
    Ok((reply.status, reply.payload))
}

async fn accepted(
    client: &mut DevClientSession,
    capability: u32,
    command: u32,
    payload: &[u8],
) -> TestResult<Vec<u8>> {
    let (status, payload) = send(client, capability, command, payload).await?;
    if status != CommandStatus::Accepted {
        return Err(format!(
            "step=command-{command} observed=status:{status:?} needed=accepted-reply"
        )
        .into());
    }
    Ok(payload)
}

async fn finish(client: &mut DevClientSession) -> TestResult {
    if client.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("step=logout observed=refused".into());
    }
    Ok(())
}

async fn state(client: &mut DevClientSession, definition: u32) -> TestResult<wire::State> {
    let request = wire::encode_request(definition).ok_or("step=state observed=request-encode")?;
    let payload = accepted(
        client,
        wire::CAPABILITY_WEAPON_PROFICIENCY_STATE_V1,
        wire::COMMAND_TYPE_WEAPON_PROFICIENCY_STATE,
        &request,
    )
    .await?;
    // With the receipt capability the reply also carries the 16-byte actor placement.
    let state = if client
        .selected_capabilities()
        .contains(&receipt::CAPABILITY_WEAPON_PROFICIENCY_RECEIPT_V1)
    {
        receipt::decode_state_with_actor(&payload).map(|(state, _)| state)
    } else {
        wire::State::decode(&payload)
    }
    .ok_or("step=state observed=decode-failed")?;
    if state.definition != definition {
        return Err(format!("step=state observed=echo-{}", state.definition).into());
    }
    Ok(state)
}

async fn catalogue_page(
    client: &mut DevClientSession,
) -> TestResult<catalogue::ProficiencyCataloguePage> {
    let payload = accepted(
        client,
        catalogue::CAPABILITY_WEAPON_PROFICIENCY_V1,
        catalogue::COMMAND_TYPE_PROFICIENCY_CATALOGUE,
        &0u32.to_be_bytes(),
    )
    .await?;
    catalogue::ProficiencyCataloguePage::decode(&payload)
        .ok_or_else(|| "step=catalogue observed=decode-failed".into())
}

const WEAPON: &str = "oteryn:item.tibia.i10390";

fn weapon_entry(
    page: catalogue::ProficiencyCataloguePage,
) -> TestResult<catalogue::ProficiencyCatalogueEntry> {
    page.entries
        .into_iter()
        .find(|entry| entry.weapon == WEAPON && entry.definition != 0)
        .ok_or_else(|| "step=catalogue observed=weapon-absent needed=weapon-catalogue".into())
}

/// The promoted profile bound to the weapon, as (definition key, definition revision).
fn profile_binding() -> TestResult<(String, String)> {
    let bindings: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../content/proficiencies/bindings.json"
    ))?;
    let binding = bindings["records"]
        .as_array()
        .and_then(|records| records.iter().find(|r| r["item"]["key"] == WEAPON))
        .map(|record| &record["profile_binding"])
        .ok_or("step=seed observed=weapon-unbound")?;
    Ok((
        binding["key"]
            .as_str()
            .ok_or("step=seed observed=profile-key-missing")?
            .to_owned(),
        binding["revision"]
            .as_str()
            .ok_or("step=seed observed=profile-revision-missing")?
            .to_owned(),
    ))
}

/// The binding the writer stores for this training line. The retained read recomputes it and
/// refuses the whole history when it differs.
fn training_binding(
    character: &[u8],
    occurrence: &[u8],
    definition: &str,
    revision: &str,
    levels: usize,
    progress: u32,
    original_revision: u64,
) -> TestResult<[u8; 33]> {
    use crate::domain::{CharacterId, CharacterRevision};
    use crate::durability::character_proficiency::{
        DurableProficiencyState, ProficiencyCause, ProficiencyChangeRequest,
        ProficiencyLineCandidate, ProficiencyOccurrence,
    };
    let state = |experience: u64| {
        DurableProficiencyState::new(WEAPON, definition, revision, experience, vec![None; levels])
    };
    let request = ProficiencyChangeRequest::new(
        ProficiencyOccurrence::from_bytes(occurrence.try_into()?)?,
        ProficiencyCause::Training,
        vec![ProficiencyLineCandidate::new(
            ProficiencyCause::Training,
            state(0)?,
            state(u64::from(progress))?,
        )?],
        None,
        [0; 32],
    )?;
    let character = CharacterId::from_bytes(character.try_into()?)
        .map_err(|_| "step=seed observed=invalid-character-id")?;
    let original = CharacterRevision::new(original_revision)
        .map_err(|_| "step=seed observed=invalid-character-revision")?;
    Ok(request.command_binding(character, original))
}

/// Write the track a training write leaves: receipt, line, row and the Character revision.
/// The database's own constraint triggers check the chain at commit.
async fn seed_experience(clients: &SeamClients<'_>, levels: usize, progress: u32) -> TestResult {
    let (definition, revision) = profile_binding()?;
    wait_character_released(clients, 1).await?;
    let character = clients.characters[1].as_slice();
    let selections: Vec<Option<i16>> = vec![None; levels];
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let mut tx = database.begin().await?;
    let occurrence: Vec<u8> = sqlx::query_scalar("SELECT uuid_send(game_character_uuid_v7())")
        .fetch_one(&mut *tx)
        .await?;
    let original: String = sqlx::query_scalar("SELECT character_revision::text FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid FOR UPDATE")
        .bind(character)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or("step=seed observed=no-progression-state")?;
    let command_binding = training_binding(
        character,
        &occurrence,
        &definition,
        &revision,
        levels,
        progress,
        original.parse()?,
    )?;
    let receipt = sqlx::query("INSERT INTO game_character_proficiency_receipts(proficiency_occurrence_id,character_id,original_character_revision,committed_character_revision,cause,command_binding,policy_digest,level_before,level_after,experience_before,experience_after,profile_revision,ruleset_revision,content_revision,simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision,committed_at) SELECT encode($2,'hex')::uuid,character_id,character_revision,character_revision+1,'training',$3,$4,level,level,total_experience,total_experience,profile_revision,ruleset_revision,content_revision,simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision,1 FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid")
        .bind(character)
        .bind(occurrence.as_slice())
        .bind(command_binding.as_slice())
        .bind([0_u8; 32].as_slice())
        .execute(&mut *tx)
        .await?;
    if receipt.rows_affected() != 1 {
        return Err("step=seed observed=no-progression-state".into());
    }
    sqlx::query("INSERT INTO game_character_proficiency_receipt_lines(proficiency_occurrence_id,character_id,committed_character_revision,cause,item_key,definition_key_before,definition_revision_before,definition_key_after,definition_revision_after,progress_before,progress_after,selections_before,selections_after) SELECT proficiency_occurrence_id,character_id,committed_character_revision,cause,$2,$3,$4,$3,$4,0,$5,$6,$6 FROM game_character_proficiency_receipts WHERE proficiency_occurrence_id=encode($1,'hex')::uuid")
        .bind(occurrence.as_slice())
        .bind(WEAPON)
        .bind(&definition)
        .bind(&revision)
        .bind(i64::from(progress))
        .bind(&selections)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_character_proficiency(character_id,item_key,definition_key,definition_revision,progress,selections,committed_character_revision,last_proficiency_occurrence_id) SELECT character_id,item_key,definition_key_after,definition_revision_after,progress_after,selections_after,committed_character_revision,proficiency_occurrence_id FROM game_character_proficiency_receipt_lines WHERE proficiency_occurrence_id=encode($1,'hex')::uuid")
        .bind(occurrence.as_slice())
        .execute(&mut *tx)
        .await?;
    for sql in [
        "UPDATE game_character_roots SET character_revision=character_revision+1 WHERE character_id=encode($1,'hex')::uuid",
        "UPDATE game_character_progression_state SET character_revision=character_revision+1 WHERE character_id=encode($1,'hex')::uuid",
    ] {
        sqlx::query(sql).bind(character).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Select perk 0 of the unlocked first level; returns `(definition, experience, revision)`.
async fn body(client: &mut DevClientSession, experience: u32) -> TestResult<(u32, u32, u64)> {
    let entry = weapon_entry(catalogue_page(client).await?)?;
    if entry.experience != experience || entry.levels.is_empty() {
        return Err(format!(
            "step=catalogue observed=experience:{} needed=weapon-proficiency-experience:{experience}",
            entry.experience
        )
        .into());
    }
    let definition = entry.definition;
    let before = state(client, definition).await?;
    let request = catalogue::SelectPerkRequest {
        definition: std::num::NonZeroU32::new(definition).ok_or("step=perk observed=zero")?,
        level: 0,
        perk: Some(0),
    };
    let payload = accepted(
        client,
        catalogue::CAPABILITY_WEAPON_PROFICIENCY_V1,
        catalogue::COMMAND_TYPE_PROFICIENCY_SELECT_PERK,
        &request.encode(),
    )
    .await?;
    let reply = catalogue::SelectPerkReply::decode(&payload)
        .ok_or("step=perk observed=reply-decode-failed")?;
    let after = state(client, definition).await?;
    let chosen = reply.selections.first().copied();
    if reply.result != catalogue::SelectPerkResult::Accepted || chosen != Some(Some(0)) {
        return Err(format!(
            "step=perk observed=reply:{:?}-selection:{chosen:?} needed=accepted-selection-of-perk-0",
            reply.result
        )
        .into());
    }
    if after.revision <= before.revision {
        return Err(format!(
            "step=perk observed=revision:{}->{} needed=state-revision-advance",
            before.revision, after.revision
        )
        .into());
    }
    Ok((definition, experience, after.revision))
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    character_prep::declare_seeded(
        "G12",
        "weapon-proficiency-experience-at-the-first-threshold",
        "earning it takes a long hunt; the row proves the state read and the perk selection",
    );
    let mut first = connect_world(clients, 0x71).await?;
    let listed = verdict::observe(catalogue_page(&mut first)).await;
    let closed = verdict::observe(finish(&mut first)).await;
    let entry = weapon_entry(listed?)?;
    closed?;
    drop(first);
    let experience = entry.thresholds[0];
    seed_experience(clients, entry.levels.len(), experience).await?;

    let mut client = connect_world(clients, 0x72).await?;
    let outcome = verdict::observe(body(&mut client, experience)).await;
    let closed = verdict::observe(finish(&mut client)).await;
    let (definition, experience, revision) = outcome?;
    closed?;
    drop(client);

    let mut fresh = connect_world(clients, 0x73).await?;
    let durable = verdict::observe(durable_selection(
        &mut fresh, definition, experience, revision,
    ))
    .await;
    let closed = verdict::observe(finish(&mut fresh)).await;
    durable?;
    closed
}

/// After relog the committed selection, experience and state revision must still be there.
async fn durable_selection(
    client: &mut DevClientSession,
    definition: u32,
    experience: u32,
    revision: u64,
) -> TestResult {
    let entry = weapon_entry(catalogue_page(client).await?)?;
    let selected = entry.levels.first().map(|level| level.selected);
    if selected != Some(Some(0)) || entry.experience != experience {
        return Err(format!(
            "step=relog observed=selection:{selected:?}-experience:{} needed=durable-perk-0-at-level-1",
            entry.experience
        )
        .into());
    }
    let after = state(client, definition).await?;
    if after.revision < revision {
        return Err(format!(
            "step=relog observed=revision:{} needed=at-least:{revision}",
            after.revision
        )
        .into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_is_one_bounded_token() {
        assert_eq!(
            compact("step=a  observed=b\nneeded=c"),
            "step=a-observed=b-needed=c"
        );
        assert!(!compact(&"x ".repeat(500)).contains(' '));
        assert!(compact(&"y".repeat(900)).len() <= 400);
    }
}
