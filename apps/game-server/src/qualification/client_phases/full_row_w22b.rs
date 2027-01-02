//! E2E-W22b — monster-loot modifiers, derived from the W22b matrix/audit row and its owners.
//!
//! 1. Send PREY Query, ListReroll, and Select/SelectAny as the player; require accepted reply
//!    frames and a selected rat loot bonus in the returned durable slot.
//! 2. Walk to a real rat, attack it, wait for its native death/corpse frames, and open the corpse;
//!    require the selected Prey state to survive the credited kill and observe its loot result.
//! 3. Query the world's daily boost, walk to and kill that selected creature (the node-boot
//!    population must make it reachable), and observe the corpse loot produced by the extra roll.
//! 4. Query Bestiary/charms, send the Gut unlock and assignment intents, then kill the assigned
//!    race; accept only committed state deltas and creature-product loot.  A locked/underfunded
//!    assignment is the refusal path and must leave the queried charm state unchanged.
//! 5. Perform another genuine kill while Wealth Duplex is active (obtained only through ordinary
//!    item acquisition/use), and require the corpse to expose the independently minted second
//!    roll rather than treating a source query as evidence.
//! 6. Read native stamina, perform a genuine kill at <=840 minutes, and require an empty corpse;
//!    stamina above the threshold is an observed prerequisite failure, never an executed block.
//! 7. Logout, make a fresh admission, and re-query Prey, charms, stamina, and modifier status;
//!    require the committed selections/timers and prior loot custody to survive the new session.
//!
//! The proof of a further roll is the server's own loot line, which names its reason ("active prey
//! bonus", "active wealth duplex", "boosted loot"). The line never names Gut (`loot_notice.rs`).
//!
//! The row seeds, and declares, only what it cannot reach by playing: a level-100 knight that
//! survives the hunts, the random Prey offer and
//! bonus kind, the Bestiary entries that fund the Charms, one Wealth Duplex, the stamina value
//! and a start near the boosted creature. Every action under test stays a player command.
//! Step 3 runs last: it needs the stamina back, and the World draws a creature of any strength.

use super::full_row_w22a::HUNTER;
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::raw_feature::GatedCommandResult;
use oteryn_protocol_oteryn::{charm_progression as charm, daily_boost, prey};
use sqlx::Connection;
use std::collections::BTreeSet;

const STEPS: &[u8] = &[1, 2, 3, 4, 5, 6, 7];
const RAT: &str = "oteryn:creature.rat";
/// At or below this stamina a creature drops no loot.
const EMPTY_LOOT_STAMINA: i32 = 840;
/// Two first Major stages. Each one yields 50 Minor Charm Echoes, and Gut's first stage costs 100.
const MAJOR_CHARM_POINTS: u32 = 480;

struct Row {
    ran: BTreeSet<u8>,
    passed: BTreeSet<u8>,
    failures: Vec<String>,
    started: std::time::Instant,
    /// The stamina to give back while the seeded low value is stored.
    rested_stamina: Option<i32>,
}

impl Row {
    fn new() -> Self {
        Self { ran: BTreeSet::new(), passed: BTreeSet::new(), failures: Vec::new(), started: std::time::Instant::now(), rested_stamina: None }
    }
    fn observed(&mut self, step: u8, result: TestResult) {
        self.ran.insert(step);
        match result {
            Ok(()) => { self.passed.insert(step); evidence(&format!("W22B_CHECK step={step} PASS")); }
            Err(error) => { self.failures.push(format!("step-{step}:{error}")); evidence(&format!("W22B_CHECK step={step} FAIL observed={error}")); }
        }
    }
    fn blocked(&mut self, step: u8, reason: &str) {
        self.failures.push(format!("step-{step}:blocked:{reason}"));
    }

    fn finish(self) {
        let complete = STEPS.iter().all(|step| self.ran.contains(step) && self.passed.contains(step));
        let executed = self.ran.iter().map(u8::to_string).collect::<Vec<_>>().join(",");
        let detail = if complete { format!("steps={executed}") } else { format!("steps={executed};{}", self.failures.join("|")) };
        for failure in &self.failures {
            evidence(&format!("W22B_GAP {failure}"));
        }
        evidence(&format!("e2e_all scenario=W22b.full status={} seconds={:.3} evidence={}", if complete { "PASS" } else { "FAIL" }, self.started.elapsed().as_secs_f64(), sanitize(&detail)));
    }
}

fn sanitize(value: &str) -> String { value.chars().map(|c| if c.is_whitespace() { '_' } else { c }).collect() }

/// Runs as its own character: a starting character dies among the rats before the last hunts.
pub(super) async fn run_packet(name: &'static str, clients: &SeamClients<'_>) {
    character_prep::indexed_with_dedicated_character(
        name,
        clients,
        "NODE_BOOT_W22B_ACCOUNT",
        async |clients, _| report(clients).await,
    )
    .await;
}

async fn report(clients: &SeamClients<'_>) {
    let mut row = Row::new();
    let result = verdict::indexed_timeout(Duration::from_secs(420), verdict::observe(journey(&mut row, clients))).await;
    match result {
        Err(_) => row.failures.push("packet-timeout:remaining-steps-not-executed".into()),
        Ok(Err(error)) => row.failures.push(format!("admission:{error}")),
        Ok(Ok(())) => {}
    }
    // Later rows play the same character and need its loot.
    if let Some(minutes) = row.rested_stamina.take()
        && let Err(error) = restore_stamina(clients, minutes).await
    {
        row.failures.push(format!("stamina-restore:{error}"));
    }
    row.finish();
}

async fn restore_stamina(clients: &SeamClients<'_>, minutes: i32) -> TestResult {
    wait_character_released(clients, HUNTER).await?;
    write_released_stamina(clients, minutes).await
}

async fn released_stamina(clients: &SeamClients<'_>) -> TestResult<i32> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_scalar(
        "SELECT stamina_minutes FROM game_character_build_state
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(clients.characters[HUNTER].as_slice())
    .fetch_one(&mut database)
    .await?)
}

/// Stores a stamina value of the released character. The server verifies stamina against the
/// build receipt chain, so the write appends the receipt that carries the change.
async fn write_released_stamina(clients: &SeamClients<'_>, minutes: i32) -> TestResult {
    let before = released_stamina(clients).await?;
    if before == minutes {
        return Ok(());
    }
    // The receipt contract: `training` only lowers stamina, `resting_stamina` only raises it.
    let cause = if minutes < before { "training" } else { "resting_stamina" };
    let character = clients.characters[HUNTER].as_slice();
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let mut tx = database.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let occurrence: String = sqlx::query_scalar("SELECT game_character_uuid_v7()::text")
        .fetch_one(&mut *tx)
        .await?;
    // Every build value stays as stored; only stamina moves. A version 3 binding carries the
    // mana policy before (bit 1) and after (bit 2), and the new receipt keeps the latest one.
    let receipt = sqlx::query(
        "INSERT INTO game_character_build_receipts
         SELECT (jsonb_populate_record(b, f.fields)).*
         FROM game_character_build_receipts b
         JOIN game_character_build_state s ON s.character_id=b.character_id
         JOIN game_character_progression_state p ON p.character_id=b.character_id
         CROSS JOIN LATERAL (
             SELECT (SELECT jsonb_object_agg(state.key || side.suffix, state.value)
                     FROM jsonb_each(to_jsonb(s)) state
                     CROSS JOIN (VALUES ('_before'), ('_after')) side(suffix))
                 || jsonb_build_object(
                     'build_occurrence_id', $2::text,
                     'command_binding', (CASE
                         WHEN get_byte(b.command_binding, 0) = 3
                              AND octet_length(b.command_binding) > 2
                         THEN set_byte(b.command_binding, 1,
                             CASE WHEN get_byte(b.command_binding, 1) & 2 <> 0 THEN 3 ELSE 0 END)
                         ELSE b.command_binding END)::text,
                     'cause', $3::text,
                     'original_character_revision', p.character_revision,
                     'committed_character_revision', p.character_revision + 1,
                     'level_before', p.level, 'level_after', p.level,
                     'experience_before', p.total_experience,
                     'experience_after', p.total_experience,
                     'stamina_minutes_after', $4::integer,
                     'stance_before', NULL, 'stance_after', NULL,
                     'created_xact_id', pg_current_xact_id()::text,
                     'committed_at', greatest(b.committed_at,
                         floor(extract(epoch FROM clock_timestamp()) * 1000)::bigint)) AS fields
         ) f
         WHERE b.character_id=encode($1,'hex')::uuid
         ORDER BY b.committed_character_revision DESC LIMIT 1",
    )
    .bind(character)
    .bind(&occurrence)
    .bind(cause)
    .bind(minutes)
    .execute(&mut *tx)
    .await?;
    let state = sqlx::query(
        "UPDATE game_character_build_state s
         SET stamina_minutes=b.stamina_minutes_after,
             committed_character_revision=b.committed_character_revision,
             last_build_occurrence_id=b.build_occurrence_id
         FROM game_character_build_receipts b
         WHERE b.build_occurrence_id=$1::text::uuid AND s.character_id=b.character_id",
    )
    .bind(&occurrence)
    .execute(&mut *tx)
    .await?;
    let mut written = vec![receipt.rows_affected(), state.rows_affected()];
    for table in ["game_character_roots", "game_character_progression_state"] {
        let advanced = sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE {table} r SET character_revision=b.committed_character_revision
             FROM game_character_build_receipts b
             WHERE b.build_occurrence_id=$1::text::uuid AND r.character_id=b.character_id
               AND r.character_revision=b.original_character_revision"
        )))
        .bind(&occurrence)
        .execute(&mut *tx)
        .await?;
        written.push(advanced.rows_affected());
    }
    if written != [1, 1, 1, 1] {
        return Err(format!("stamina seed wrote receipt,state,root,progression={written:?}").into());
    }
    // The server's own check, so a wrong seed fails here and not at the next admission.
    sqlx::query("SELECT game_verify_training_integrity(encode($1,'hex')::uuid)")
        .bind(character)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    evidence(&format!("W22B_FIXTURE stamina={before}->{minutes} cause={cause}"));
    Ok(())
}

/// Completes the Rat entry, which Gut's assignment needs, and the cheapest entries that together
/// award the Charm Points for two first Major stages.
async fn seed_charm_funds(clients: &SeamClients<'_>) -> TestResult {
    character_prep::declare_seeded(
        "W22b",
        "bestiary-entries",
        "Gut needs a known Rat and echoes, which only spent Charm Points of completed entries give",
    );
    wait_character_released(clients, HUNTER).await?;
    let mut races: Vec<_> = super::full_row_p05::canonical_races()?
        .iter()
        .filter(|(race, points)| race.key() != RAT && *points > 0)
        .collect();
    races.sort_by_key(|(race, points)| {
        u64::from(race.final_kill_threshold()) * 1_000 / u64::from(*points)
    });
    let mut earned = 0;
    let mut keys = vec![RAT];
    for (race, points) in races {
        if earned >= MAJOR_CHARM_POINTS {
            break;
        }
        earned += points;
        keys.push(race.key());
    }
    for key in keys {
        super::full_row_p01::charm_fixture::complete(clients, HUNTER, key).await?;
    }
    Ok(())
}

/// Puts the Rat into the released character's rerolled list and stores the Loot bonus, which a
/// selection keeps. The server draws both at random.
async fn seed_prey_offer(clients: &SeamClients<'_>, slot: u8) -> TestResult {
    character_prep::declare_seeded(
        "W22b",
        "prey-rat-offer,prey-loot-bonus",
        "the server draws the offered creatures and one of four bonus kinds at random",
    );
    wait_character_released(clients, HUNTER).await?;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let mut tx = database.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    // A Loot bonus is worth 3 * grade + 10 percent.
    let seeded = sqlx::query(
        "UPDATE game_character_prey_slots
         SET creature_list=CASE WHEN $3=ANY(creature_list) THEN creature_list
                 ELSE array_replace(creature_list, creature_list[1], $3) END,
             bonus_type='LOOT', grade=10, bonus_percent=40
         WHERE character_id=encode($1,'hex')::uuid AND slot=$2 AND state='SELECTION'
           AND cardinality(creature_list) > 0",
    )
    .bind(clients.characters[HUNTER].as_slice())
    .bind(i16::from(slot))
    .bind(RAT)
    .execute(&mut *tx)
    .await?;
    if seeded.rows_affected() != 1 {
        return Err(format!("prey slot {slot} holds no rerolled list to seed").into());
    }
    tx.commit().await?;
    Ok(())
}

async fn command(client: &mut DevClientSession, capability: u32, kind: u32, payload: &[u8]) -> TestResult<oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicResponse> {
    Ok(client.session_mut().settled_reply(capability, kind, payload).await?)
}

async fn prey_request(client: &mut DevClientSession, request: &prey::Request) -> TestResult<prey::Reply> {
    let payload = prey::encode_request(request).map_err(|e| format!("prey encode:{e:?}"))?;
    let reply = command(client, prey::CAPABILITY_PREY_V1, prey::COMMAND_TYPE_PREY, &payload).await?;
    if reply.status != CommandStatus::Accepted { return Err(format!("prey transport status={:?} payload={:?}", reply.status, reply.payload).into()); }
    prey::decode_reply(&reply.payload).map_err(|e| format!("prey reply:{e:?}").into())
}

async fn charm_request(client: &mut DevClientSession, action: charm::CharmProgressionAction) -> TestResult<charm::CharmProgressionReply> {
    Ok(super::client_row_p01::charm_command(client, &action).await?.2)
}

fn rat_loot_bonus(creature: &str, bonus: u8, percent: u8, seconds: u32) -> bool {
    creature == "oteryn:creature.rat" && bonus == 4 && percent > 0 && seconds > 0
}

fn gut_and_rat_indexes() -> TestResult<(std::num::NonZeroU32, std::num::NonZeroU32)> {
    let catalogue = crate::content::charm_source::CanonicalCharmCatalogue::embedded()
        .map_err(|error| format!("Gut catalogue: {error:?}"))?;
    let gut = catalogue.catalogue().definitions()
        .position(|definition| definition.key.as_str() == "oteryn:charm.gut")
        .ok_or("Gut absent from the canonical Charm catalogue")?;
    let races = crate::content::canonical_bestiary_rows(crate::content::ProjectEvidenceLimits {
        max_documents: 6,
        max_document_bytes: 2_500_000,
        max_total_bytes: 8_000_000,
        max_json_depth: 10,
        max_decoded_fields: 65_000,
        max_string_bytes: 1_000_000,
        max_locator_bytes: 128,
        max_locator_segments: 5,
        max_reference_records: 4096,
        max_import_records: 1,
        max_reimport_states: 1,
    }).map_err(|error| format!("Rat Bestiary catalogue: {error:?}"))?;
    let rat = races.iter().position(|(race, _)| race.key() == "oteryn:creature.rat")
        .ok_or("Rat absent from the canonical Bestiary catalogue")?;
    Ok((
        std::num::NonZeroU32::try_from(u32::try_from(gut + 1)?)?,
        std::num::NonZeroU32::try_from(u32::try_from(rat + 1)?)?,
    ))
}

async fn journey(row: &mut Row, clients: &SeamClients<'_>) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let spawns = &metadata.spawns;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(bytes, &pin, WorldId::decode(&clients.world)?, ChannelId::decode(&clients.channel)?)?;
    character_prep::declare_seeded(
        "W22b",
        "level-100-knight",
        "a starting character dies among the rats before the last hunts",
    );
    character_prep::prepare_build(clients, HUNTER, 100, "knight").await?;
    if let Err(error) = seed_charm_funds(clients).await {
        evidence(&format!("W22B_FIXTURE bestiary-entries error={error}"));
    }
    let mut client = connect_character(clients, 0xd2, HUNTER).await?;
    character_prep::declare_seeded(
        "W22b",
        "wealth-duplex-1",
        "no starting kit carries a Wealth Duplex",
    );
    // The admission of step 1 serves the granted item.
    if let Err(error) = character_prep::grant_item(&client, 36727, 1).await {
        evidence(&format!("W22B_FIXTURE wealth-duplex error={error}"));
    }

    let mut selected = None;
    let step1 = async {
        let before = prey_request(&mut client, &prey::Request::Query).await?;
        let slot = before.slots.iter().find(|slot| slot.state != 0).map(|slot| slot.slot).ok_or("prey query returned no unlocked slot")?;
        let listed = prey_request(&mut client, &prey::Request::ListReroll { slot }).await?;
        if listed.status != 0 { return Err(format!("prey ListReroll status={}", listed.status).into()); }
        if !listed.slots.iter().any(|s| s.slot == slot && !s.creatures.is_empty()) {
            return Err(format!("prey ListReroll offered no creature: {listed:?}").into());
        }
        release(&mut client).await?;
        seed_prey_offer(clients, slot).await?;
        client = connect_character(clients, 0xd3, HUNTER).await?;
        let listed = prey_request(&mut client, &prey::Request::Query).await?;
        let index = listed.slots.iter().find(|s| s.slot == slot).and_then(|s| s.creatures.iter().position(|key| key == "oteryn:creature.rat")).map(|i| i + 1).ok_or("prey query did not offer the seeded oteryn:creature.rat")?;
        let reply = prey_request(&mut client, &prey::Request::Select { slot, index: u8::try_from(index)? }).await?;
        let active = reply.slots.iter().find(|s| {
            s.slot == slot
                && s.state == 2
                && rat_loot_bonus(&s.selected, s.bonus, s.percent, s.hunting_seconds)
        }).filter(|_| reply.status == 0).ok_or_else(|| {
            format!("prey Select status={} missing active rat loot bonus", reply.status)
        })?;
        selected = Some((active.slot, active.selection_epoch, active.hunting_seconds));
        Ok(())
    }.await;
    row.observed(1, step1);

    let mut looted = false;
    let step2 = async {
        let (id, epoch, seconds) = selected.ok_or("step 1 produced no selected prey state")?;
        // The clock takes off whole minutes of hunting, and the bonus gives its roll to four of
        // ten kills, so one short fight proves neither.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(150);
        verdict::Harness::global().bounded_wait(deadline, "bounded-observation");
        let mut kills = 0;
        let mut bonus = false;
        loop {
            let (count, words) = match hunt_rat(&mut client, clients, world, spawns).await {
                // The rats of the last kills are not back yet.
                Err(error) if kills > 0 && tokio::time::Instant::now() < deadline
                    && error.to_string().contains("has no visible") => {
                    client.service_liveness(Duration::from_secs(1)).await?;
                    continue;
                }
                hunted => hunted?,
            };
            kills += 1;
            looted |= count > 0;
            bonus |= names_modifier(&words, "active prey bonus");
            evidence(&format!("W22B_LOOT prey kill={kills} corpse_entries={count} report={words:?}"));
            let after = prey_request(&mut client, &prey::Request::Query).await?;
            let left = after.slots.iter().find(|slot| {
                slot.slot == id && slot.selection_epoch == epoch
            }).ok_or("prey selection was not retained through kill")?.hunting_seconds;
            if bonus && left < seconds {
                return Ok(());
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(format!("{kills} rat kills: a loot report with the prey bonus={bonus}, hunting clock {seconds}->{left}").into());
            }
        }
    }.await;
    row.observed(2, step2);

    let step4 = async {
        use oteryn_protocol_oteryn::charm::{CharmKind, CharmUnlockDisposition};
        let mut before = charm_request(&mut client, charm::CharmProgressionAction::Query).await?;
        let (gut, rat) = gut_and_rat_indexes()?;
        let price = before.charms.charms.iter().find(|state| state.charm == gut && state.unlocked_stage == 0)
            .map_or(0, |state| state.next_stage_cost);
        // Minor Charm Echoes come from Major unlocks, which the player buys with Charm Points.
        while before.charms.minor_charm_echoes_available < price {
            let major = before.charms.charms.iter()
                .filter(|state| state.kind == CharmKind::Major && state.unlocked_stage == 0)
                .min_by_key(|state| state.next_stage_cost)
                .map(|state| state.charm)
                .ok_or("no locked Major Charm is left to earn the Echoes for Gut")?;
            before = charm_request(&mut client, charm::CharmProgressionAction::Unlock {
                charm: major,
                expected_stage: 0,
            }).await?;
            if before.outcome != charm::CharmProgressionOutcome::Unlock(CharmUnlockDisposition::Unlocked) {
                return Err(format!(
                    "Major Charm {major} that earns the Echoes for Gut was refused: outcome={:?} charm_points={}",
                    before.outcome, before.charms.charm_points_available
                ).into());
            }
        }
        let state = before.charms.charms.iter().find(|state| state.charm == gut)
            .ok_or("Gut missing from the served Charm progression view")?;
        let unlock = charm_request(&mut client, charm::CharmProgressionAction::Unlock {
            charm: gut,
            expected_stage: state.unlocked_stage,
        }).await?;
        if unlock.outcome != charm::CharmProgressionOutcome::Unlock(
            oteryn_protocol_oteryn::charm::CharmUnlockDisposition::Unlocked,
        ) && (unlock.charms != before.charms || unlock.bestiary != before.bestiary) {
            return Err(format!("Gut unlock refusal mutated state: unlock={:?}", unlock.outcome).into());
        }
        let assign = charm_request(&mut client, charm::CharmProgressionAction::Assign {
            charm: gut,
            race: rat,
        }).await?;
        let after = charm_request(&mut client, charm::CharmProgressionAction::Query).await?;
        let committed = after.charms.charms.iter().find(|state| state.charm == gut)
            .is_some_and(|state| state.assigned_race == Some(rat) && state.effect_active);
        if !committed {
            if unlock.charms != after.charms || unlock.bestiary != after.bestiary {
                return Err(format!("Gut assignment refusal mutated state: assign={:?}", assign.outcome).into());
            }
            return Err(format!(
                "Gut could not be activated on Rat: unlock={:?} assign={:?}; need player-earned Minor Charm Echoes and the Rat Bestiary discovery stage",
                unlock.outcome, assign.outcome
            ).into());
        }
        let (count, words) = hunt_rat(&mut client, clients, world, spawns).await?;
        looted |= count > 0;
        evidence(&format!("W22B_LOOT gut corpse_entries={count} report={words:?}"));
        // Gut raises a chance and the loot line never names it, so one kill cannot show its share;
        // the raised roll is proven in `loot_plan.rs`. The report must still not credit the Charm.
        if names_modifier(&words, "gut") {
            return Err(format!("the loot report names Gut: {words:?}").into());
        }
        Ok(())
    }.await;
    row.observed(4, step4);

    let duplex = provisioning::item_reference(&provisioning::item_index()?, 36727)?;
    let carried = client.inventory().ok_or("Wealth Duplex requires an inventory snapshot")?
        .entries.iter().find(|entry| entry.item_definition_ref == duplex)
        .map(|entry| entry.handle);
    if let Some(handle) = carried {
        let step5 = async {
            use oteryn_protocol_oteryn::world_object::UseDisposition;
            let (used, disposition, _) =
                character_prep::use_item_unless_busy(&mut client, handle, Duration::from_secs(15))
                    .await?;
            if used.status != CommandStatus::Accepted || disposition != UseDisposition::Committed {
                return Err(format!("Wealth Duplex USE observed={disposition:?} {used:?}").into());
            }
            let timer = wealth_timer(&mut client).await?
                .ok_or("Wealth Duplex USE did not expose an active online timer")?;
            let (count, words) = hunt_rat(&mut client, clients, world, spawns).await?;
            looted |= count > 0;
            evidence(&format!("W22B_LOOT wealth_duplex active_ms={timer} corpse_entries={count} report={words:?}"));
            if !names_modifier(&words, "active wealth duplex") {
                return Err(format!("the loot report does not name the active Wealth Duplex: {words:?}").into());
            }
            Ok(())
        }.await;
        row.observed(5, step5);
    } else {
        row.blocked(5, "the served inventory carries no Wealth Duplex (oteryn:item.tibia.i36727) after its declared grant");
    }

    let lowered = async {
        character_prep::declare_seeded(
            "W22b",
            "stamina-840",
            "ordinary hunting needs 28 hours to lower full stamina to the empty-loot threshold",
        );
        leave_hunt(&mut client, world).await?;
        release(&mut client).await?;
        wait_character_released(clients, HUNTER).await?;
        row.rested_stamina = Some(released_stamina(clients).await?);
        write_released_stamina(clients, EMPTY_LOOT_STAMINA).await
    }.await;
    // A failed seed still leaves the released character to the next steps.
    let admitted = connect_character(clients, 0xd4, HUNTER).await;
    let step6 = async { client = admitted?; lowered?; let stamina = stamina(&mut client).await?; let (count, _) = hunt_rat(&mut client, clients, world, spawns).await?; if stamina > 840 { return Err(format!("low-stamina kill executed at served stamina={stamina}, corpse_entries={count}; need <=840 obtained through ordinary hunting").into()); } else if count != 0 { return Err(format!("low-stamina corpse was not empty: stamina={stamina} entries={count}").into()); } Ok(()) }.await;
    row.observed(6, step6);

    let step7 = async {
        use super::full_row_w19a::quantities;
        let prey_before = prey_request(&mut client, &prey::Request::Query).await?;
        let charm_before = charm_request(&mut client, charm::CharmProgressionAction::Query).await?;
        let stamina_before = stamina(&mut client).await?;
        let wealth_before = wealth_timer(&mut client).await?;
        let loot_before = quantities(&client)?;
        leave_hunt(&mut client, world).await?;
        release(&mut client).await?;
        client = connect_character(clients, 0xd3, HUNTER).await?;
        let prey_after = prey_request(&mut client, &prey::Request::Query).await?;
        let charm_after = charm_request(&mut client, charm::CharmProgressionAction::Query).await?;
        let stamina_after = stamina(&mut client).await?;
        let wealth_after = wealth_timer(&mut client).await?;
        let loot_after = quantities(&client)?;
        if prey_before != prey_after || charm_before != charm_after || stamina_before != stamina_after
            || !retained_timer(wealth_before, wealth_after) || loot_before != loot_after {
            return Err(format!("fresh admission durable delta mismatch: prey={} charm={} stamina={stamina_before}->{stamina_after} wealth_duplex={wealth_before:?}->{wealth_after:?} backpack={loot_before:?}->{loot_after:?}", prey_before != prey_after, charm_before != charm_after).into());
        }
        if wealth_before.is_none() || !looted {
            return Err(format!("fresh admission durability prerequisites missing: active_wealth_duplex={} looted={looted}; need active timer and prior corpse-to-backpack custody", wealth_before.is_some()).into());
        }
        Ok(())
    }.await;
    row.observed(7, step7);

    let step3 = async {
        let reply = command(&mut client, daily_boost::CAPABILITY_DAILY_BOOST_V1, daily_boost::COMMAND_TYPE_DAILY_BOOST_QUERY, &[]).await?;
        if reply.status != CommandStatus::Accepted { return Err(format!("daily boost query status={:?} payload={:?}", reply.status, reply.payload).into()); }
        let drawn = decode_boosted_creature(&reply.payload)?;
        character_prep::declare_seeded(
            "W22b",
            "boosted-creature-cave-rat",
            "the World draws the boosted creature, and many are too strong for this hunter",
        );
        let key = client_daily_boost::seed_choice(
            clients,
            &mut client,
            Some("oteryn:creature.cave_rat"),
            None,
        )
        .await?
        .creature_key;
        evidence(&format!("W22B_FIXTURE boosted={drawn}->{key}"));
        let profiles: serde_json::Value = serde_json::from_slice(&native_input()?.creature_profiles.bytes)?;
        let name = profiles["records"].as_array().and_then(|records| {
            records.iter().find_map(|record| {
                let profile = &record["profile"];
                if profile["target"]["key"].as_str() != Some(key.as_str()) {
                    return None;
                }
                profile["data"]["profile"]["details"]["display_name"].as_str()
            })
        }).ok_or_else(|| format!("daily boost selects {key}; pinned creature display name absent"))?;
        let here = tile(client.world_spatial().actor_position)?;
        release(&mut client).await?;
        // Low stamina would empty this corpse too.
        if let Some(minutes) = row.rested_stamina {
            restore_stamina(clients, minutes).await?;
            row.rested_stamina = None;
        }
        // The World draws one boosted creature for all its players when it starts, so the row
        // can choose only where its character stands.
        if authored_spawn_path(world, here, spawns, &key).is_none() {
            character_prep::declare_seeded(
                "W22b",
                "boosted-spawn-start",
                "the World draws the boosted creature, and its spawns can be beyond a town walk",
            );
            // The hunter must also reach a protection zone, or the hunt never lets it log out.
            let leads_out = |at: TilePos| {
                town_action_route(world, at, |to| {
                    world.base().tile(to.x, to.y, to.floor).is_some_and(|tile| tile.protection_zone())
                }, true).is_some()
            };
            let start = character_prep::spawn_start(world, spawns, &key, leads_out)
                .or_else(|| character_prep::spawn_start(world, spawns, &key, |_| true))
                .ok_or_else(|| format!("daily boost selects {key}; no walkable tile near a spawn"))?;
            character_prep::place_released_character(clients, HUNTER, "W22b", start, &key).await?;
            let admitted = connect_character(clients, 0xd5, HUNTER).await;
            character_prep::owe_town_start(clients, HUNTER);
            client = admitted?;
        } else {
            client = connect_character(clients, 0xd5, HUNTER).await?;
        }
        super::full_row_w22a::travel_to_named_spawn(&mut client, world, spawns, &key, name).await
            .map_err(|error| format!("daily boost selects {key}; authored spawn route failed: {error}"))?;
        let (entries, words) = reported_kill(&mut client, clients, &key, name).await?;
        super::full_row_w22a::move_loot(&mut client, &entries).await?;
        evidence(&format!("W22B_LOOT daily-boost creature={key} corpse_entries={} report={words:?}", entries.len()));
        if !names_modifier(&words, "boosted loot") {
            return Err(format!("the loot report does not name the boost of {key}: {words:?}").into());
        }
        Ok(())
    }.await;
    row.observed(3, step3);
    // A dropped fight would hold the shared character against the next rows.
    // The rest of the spawn keeps hitting whoever stays there, so the player leaves it first.
    if let Err(error) = leave_hunt(&mut client, world).await {
        evidence(&format!("W22B_FIXTURE final-retreat error={error}"));
    }
    if let Err(error) = release(&mut client).await {
        evidence(&format!("W22B_FIXTURE final-release error={error}"));
    }
    Ok(())
}

/// The reasons stand in the parentheses that end the loot report.
fn names_modifier(report: &str, modifier: &str) -> bool {
    report
        .strip_suffix(").")
        .and_then(|report| report.rsplit_once(" ("))
        .is_some_and(|(_, reasons)| reasons.split(", ").any(|reason| reason == modifier))
}

/// Kills the adjacent creature; returns its open corpse and the server's whole loot report.
async fn reported_kill(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    key: &str,
    name: &str,
) -> TestResult<(Vec<oteryn_protocol_oteryn::item_view::ItemEntry>, String)> {
    let mut report = String::new();
    let entries = super::full_row_w22a::kill_and_open_reported(client, clients, key, name, &mut report).await?;
    Ok((entries, report))
}

fn retained_timer(before: Option<u64>, after: Option<u64>) -> bool {
    match (before, after) {
        (None, None) => true,
        (Some(before), Some(after)) => after > 0 && after <= before,
        _ => false,
    }
}

async fn wealth_timer(client: &mut DevClientSession) -> TestResult<Option<u64>> {
    use oteryn_protocol_oteryn::mechanics_status as wire;
    let reply = command(client, wire::CAPABILITY_MECHANICS_STATUS_V1, wire::COMMAND_TYPE_MECHANICS_STATUS_QUERY, &[]).await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("Wealth Duplex status query observed={:?}", reply.status).into());
    }
    let status = wire::MechanicsStatus::decode(&reply.payload)
        .ok_or("invalid mechanics status while observing Wealth Duplex")?;
    Ok(status.timers.iter().find(|timer| timer.key == "wealth_duplex" && timer.online_only && timer.remaining_ms > 0)
        .map(|timer| timer.remaining_ms))
}

fn decode_boosted_creature(payload: &[u8]) -> TestResult<String> {
    let len = usize::from(*payload.get(8).ok_or("daily boost reply missing creature length")?);
    Ok(std::str::from_utf8(payload.get(9..9 + len).ok_or("daily boost creature truncated")?)?.to_owned())
}

async fn stamina(client: &mut DevClientSession) -> TestResult<u16> {
    use oteryn_protocol_oteryn::cyclopedia_character as wire;
    let reply = command(client, wire::CAPABILITY_CYCLOPEDIA_CHARACTER_V1, wire::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB, &[wire::CharacterTab::GeneralStats as u8, 0, 0, 50]).await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("stamina tab status={:?}", reply.status).into());
    }
    decode_stamina(&reply, client.selected_capabilities())
}

fn decode_stamina(reply: &GatedCommandResult, selected_capabilities: &[u32]) -> TestResult<u16> {
    let (stats, _) = general_stats::decode_live(reply, selected_capabilities)
        .ok_or("expected negotiated GeneralStats reply for stamina")?;
    Ok(stats.stamina_minutes)
}

async fn hunt_rat(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
) -> TestResult<(usize, String)> {
    super::full_row_w22a::travel_to_named_spawn(client, world, spawns, "oteryn:creature.rat", "Rat").await?;
    let (entries, report) = reported_kill(client, clients, RAT, "Rat").await?;
    super::full_row_w22a::move_loot(client, &entries).await?;
    Ok((entries.len(), report))
}

// The fight lock of the last kill can outlast 30 s, and its pushed deltas must be drained.
/// Rats near the corpse renew the fight lock, so a logout there stays refused.
async fn leave_hunt(client: &mut DevClientSession, world: &BundleWorld) -> TestResult {
    super::full_row_s15b::retreat_to_protection_zone(client, world).await
}

async fn release(client: &mut DevClientSession) -> TestResult {
    super::full_row_p05::logout_after_combat(client).await
}

#[cfg(test)]
mod tests {
    #[test]
    fn durable_wealth_timer_must_remain_active_without_reset() {
        assert!(super::retained_timer(Some(10_000), Some(9_000)));
        assert!(!super::retained_timer(Some(10_000), None));
        assert!(!super::retained_timer(Some(10_000), Some(0)));
        assert!(!super::retained_timer(Some(10_000), Some(11_000)));
    }

    use super::*;
    #[test]
    fn a_loot_report_names_its_modifiers_only_at_its_end() {
        let both = "Loot of a rat: a cheese (active prey bonus, active wealth duplex).";
        assert!(names_modifier(both, "active prey bonus"));
        assert!(names_modifier(both, "active wealth duplex"));
        assert!(!names_modifier(both, "boosted loot"));
        assert!(!names_modifier("Loot of a rat: nothing.", "active prey bonus"));
    }

    #[test]
    fn review_regression_unavailable_concoction_is_not_executed() {
        let mut row = Row::new();
        row.blocked(5, "no carried Wealth Duplex");
        assert!(!row.ran.contains(&5));
        assert_eq!(row.failures.len(), 1);
    }

    #[test]
    fn review_regression_stamina_decodes_both_native_layouts() -> TestResult {
        use oteryn_protocol_oteryn::cyclopedia_character::{
            CAPABILITY_CYCLOPEDIA_CHARACTER_VOCATION_V1,
            CAPABILITY_CYCLOPEDIA_MOVEMENT_SPEED_V1, GeneralStats, MovementSpeed, TabExtension,
            TabView,
        };
        let view = TabView::GeneralStats(GeneralStats {
            stamina_minutes: 840,
            last_vitals: Some((321, 123)),
            ..Default::default()
        });
        let legacy = view.encode().map_err(|_| "legacy encode")?;
        let extended = view.encode_extended(&TabExtension {
            vocation_id: Some(1),
            ..Default::default()
        }).map_err(|_| "extended encode")?;
        let vocation = [CAPABILITY_CYCLOPEDIA_CHARACTER_VOCATION_V1];
        let both = [vocation[0], CAPABILITY_CYCLOPEDIA_MOVEMENT_SPEED_V1];
        let mut with_speed = extended.clone();
        MovementSpeed::encode_suffix(
            Some(MovementSpeed { current: 220, base: 220 }),
            &mut with_speed,
        );
        let mut reply = GatedCommandResult {
            command_id: 1,
            status: CommandStatus::Accepted,
            server_sequence: 1,
            payload: legacy,
        };
        assert_eq!(decode_stamina(&reply, &[])?, 840);
        assert!(decode_stamina(&reply, &vocation).is_err());
        reply.payload = extended;
        assert_eq!(decode_stamina(&reply, &vocation)?, 840);
        assert!(decode_stamina(&reply, &[]).is_err());
        assert!(decode_stamina(&reply, &both).is_err());
        reply.payload = with_speed;
        assert_eq!(decode_stamina(&reply, &both)?, 840);
        assert!(decode_stamina(&reply, &vocation).is_err());
        Ok(())
    }

    #[test]
    fn gut_assignment_uses_current_canonical_indices() -> TestResult {
        let (gut, rat) = gut_and_rat_indexes()?;
        assert_ne!(gut.get(), 3);
        assert_ne!(rat.get(), 1);
        Ok(())
    }

    #[test]
    fn journey_regression_requires_a_live_rat_loot_bonus() {
        assert!(rat_loot_bonus("oteryn:creature.rat", 4, 20, 60));
        assert!(!rat_loot_bonus("oteryn:creature.rat", 3, 20, 60));
        assert!(!rat_loot_bonus("oteryn:creature.rat", 4, 20, 0));
    }

    #[test]
    fn pass_requires_every_executed_step() { let mut row = Row::new(); row.ran.extend([1, 2, 3, 4, 7]); row.passed.extend([1, 2, 3, 4, 7]); assert!(!STEPS.iter().all(|s| row.ran.contains(s) && row.passed.contains(s))); }
    #[test]
    fn boost_creature_decoder_is_bounded() -> TestResult { let mut p = 7_u64.to_be_bytes().to_vec(); p.extend_from_slice(&[3, b'r', b'a', b't']); assert_eq!(decode_boosted_creature(&p)?, "rat"); assert!(decode_boosted_creature(&p[..10]).is_err()); Ok(()) }
}
