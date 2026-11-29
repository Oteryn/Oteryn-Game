//! C17c replays the original admission and cast frames through the client Session.
use super::*;
use oteryn_dev_client::native_session::{self, Session, SessionStream};
use oteryn_dev_client::{ChatDisposition, client_ui::chat};
use oteryn_protocol_oteryn::appearance::{self, Look};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

// Tibia Fandom Creature Illusion, revision 2026-05-06T18:45:41Z.
const MANA_COST: u32 = 100;
const COOLDOWN_US: u64 = 2_000_000;
const DURATION_US: u64 = 180_000_000;
const WORDS: &str = "utevo res ina \"rat\"";

const RAT: Look = Look::Outfit {
    look_type: 21,
    colours: [0; 4],
    addons: 0,
};

#[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct CastEvidence {
    session: [u8; 16],
    admission_sequence: u64,
    capabilities: Vec<u32>,
    baseline_look_type: u32,
    command_id: u64,
    result_sequence: u64,
    repeat_command: u64,
    repeat_sequence: u64,
    wait_seconds: u32,
    mapping_sequence: u64,
    last_sequence: u64,
    mana_before: u32,
    mana: u32,
    soul: u32,
}

#[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct ExpiryEvidence {
    session: [u8; 16],
    admission_sequence: u64,
    capabilities: Vec<u32>,
    mapping_sequences: Vec<u64>,
    mapping_sequence: u64,
    expires_us: u64,
    observed_us: u64,
    rebase_us: u64,
}

fn capture_file(root: &std::path::Path, name: &str, bytes: &[u8]) -> TestResult {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o400)
        .open(root.join(name))?;
    std::io::Write::write_all(&mut file, bytes)?;
    Ok(())
}

#[test]
#[ignore = "requires a fresh C17c client qualification capture"]
fn creature_illusion_client_replay() -> TestResult {
    let root = PathBuf::from(required("E2E_ALL_CAPTURE_DIR")?);
    let frames = std::fs::read(root.join("c17c-server.wire"))?;
    let commands = std::fs::read(root.join("c17c-commands.wire"))?;
    let (character, live, expiry): ([u8; 16], CastEvidence, ExpiryEvidence) =
        serde_json::from_slice(&std::fs::read(root.join("c17c-observed.json"))?)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let expiry_frames = std::fs::read(root.join("c17c-expiry-server.wire"))?;
    let expiry_commands = std::fs::read(root.join("c17c-expiry-commands.wire"))?;
    runtime.block_on(async {
        let character = crate::foundation::CharacterId::decode(&character)?;
        replay_capture(&frames, &commands, character, &live).await?;
        let replayed = harness_support::replay_production_path(
            &expiry_frames,
            &expiry_commands,
            replay_admission(character),
            async |client| {
                let observed =
                    observe_expiry(client, &live, expiry.rebase_us, expiry.expires_us).await?;
                let logout = client.logout().await?;
                client.drain_through_logout(logout).await?;
                Ok(observed)
            },
        )
        .await?;
        if replayed != expiry {
            return Err(format!("C17c expiry replay differed: {replayed:?} != {expiry:?}").into());
        }
        evidence(&format!(
            "C17C_REPLAY status=PASS session={} cast_sequence={} repeat_sequence={} expiry_session={} expiry_sequence={}",
            uuid_text(&live.session), live.result_sequence, live.repeat_sequence,
            uuid_text(&expiry.session), expiry.mapping_sequence
        ));
        Ok(())
    })
}

fn replay_admission(
    character: crate::foundation::CharacterId,
) -> native_session::Admission<'static> {
    native_session::Admission {
        appearance_items: None,
        schema_revision: 1,
        character_id: character,
        admission_material: b"offline-replay",
        client_build_id: "oteryn-dev-client/world-qualification",
        supported_capabilities: oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES,
        deadline: Duration::from_secs(5),
    }
}

async fn replay_capture(
    frames: &[u8],
    commands: &[u8],
    character: crate::foundation::CharacterId,
    live: &CastEvidence,
) -> TestResult {
    let replayed = harness_support::replay_production_path(
        frames,
        commands,
        replay_admission(character),
        async |client| {
            let replayed = cast_rat(client, live.baseline_look_type).await?;
            let logout = client.logout().await?;
            client.drain_through_logout(logout).await?;
            Ok(replayed)
        },
    )
    .await?;
    if &replayed != live {
        return Err(
            format!("C17c replay evidence mismatch: live={live:?} replay={replayed:?}").into(),
        );
    }
    Ok(())
}

async fn prepared_stats<S: SessionStream>(client: &mut Session<S>) -> TestResult {
    use oteryn_dev_client::client_ui::cyclopedia_character as ui;
    use oteryn_protocol_oteryn::cyclopedia_character as wire;
    let mut panel = ui::CyclopediaCharacterPanel {
        selected: true,
        limit: 1,
        extensions: ui::TabExtensions {
            vocation: client
                .selected_capabilities()
                .contains(&wire::CAPABILITY_CYCLOPEDIA_CHARACTER_VOCATION_V1),
            death_details: false,
        },
        ..Default::default()
    };
    let request = ui::request(&mut panel, ui::Intent::Tab)
        .ok_or("C17c native GeneralStats request unavailable")?;
    let result = client
        .gated_command(request.capability, request.kind, &request.payload)
        .await?;
    if result.status != CommandStatus::Accepted || !ui::apply_result(&mut panel, &result) {
        return Err(format!("C17c GeneralStats refused: {result:?}").into());
    }
    let stats = panel
        .general
        .ok_or("C17c GeneralStats panel omitted statistics")?;
    let vocation = panel.vocation_id;
    if stats.level != 23 || vocation != wire::vocation_id("sorcerer") {
        return Err(format!("C17c seeded stats differ: {stats:?} vocation={vocation:?}").into());
    }
    evidence(&format!(
        "C17C_PREP level={} vocation={vocation:?}",
        stats.level
    ));
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    character_prep::declare_seeded(
        "C17c.client",
        "sorcerer-level-23",
        "ordinary leveling exceeds the client capture budget",
    );
    let dedicated =
        character_prep::dedicated_character(clients, "NODE_BOOT_C17C_CLIENT_ACCOUNT").await?;
    let scope = dedicated.clients(clients);
    let mut client = connect_character(&scope, 0x31, 0).await?;
    let seed_session = client.join_snapshot().game_session_id;
    request_fixture_control(
        uuid_text(seed_session.as_bytes()),
        "--profile",
        "f5-c17c".to_owned(),
    )
    .await?;
    evidence(&format!(
        "FIXTURE row=C17c.client profile=f5-c17c level=23 vocation=sorcerer session={}",
        uuid_text(seed_session.as_bytes())
    ));
    harness_support::asserted_logout(&mut client, scope.url).await?;
    drop(client);

    let baseline_look_type = starter_look(&scope).await?;
    let custody = committed_inventory(&scope).await?;
    let carried = carried_weight(&custody)?;

    let (cast, frames, commands) = native_session::capture_gameplay_exchange(async {
        let mut client = connect_character(&scope, 0x31, 0).await?;
        if client.join_snapshot().game_session_id == seed_session {
            return Err("C17c seeded admission reused its original session".into());
        }
        let cast = cast_rat(client.session_mut(), baseline_look_type).await?;
        harness_support::asserted_logout(&mut client, scope.url).await?;
        Ok::<_, Box<dyn std::error::Error>>(cast)
    })
    .await;
    let cast = cast?;
    let frames = frames.ok_or("C17c transcript exceeded the capture bound")?;
    let commands = commands.ok_or("C17c commands exceeded the capture bound")?;
    audit_frames(
        &frames,
        &cast.capabilities,
        cast.admission_sequence,
        carried,
        &[cast.mapping_sequence],
        VitalsAudit::Cast(&cast),
    )
    .await?;
    let (expiry, expiry_frames, expiry_commands) =
        native_session::capture_gameplay_exchange(async {
            let mut fresh = connect_character(&scope, 0x31, 0).await?;
            let session = *fresh.join_snapshot().game_session_id.as_bytes();
            if session == cast.session || session == *seed_session.as_bytes() {
                return Err("C17c active relog reused an original session".into());
            }
            let remaining_us = assert_committed_cast(&scope, &cast).await?;
            if committed_inventory(&scope).await? != custody {
                return Err("C17c active relog changed durable inventory custody".into());
            }
            let restored = server_time(&format!(
                "SEAM_EVIDENCE condition_outfit_restored session={} rebase_us=",
                uuid_text(&session)
            ))?;
            let due = restored
                .checked_add(remaining_us)
                .ok_or("C17c expiry overflow")?;
            let expiry = observe_expiry(fresh.session_mut(), &cast, restored, due).await?;
            harness_support::asserted_logout(&mut fresh, scope.url).await?;
            Ok::<_, Box<dyn std::error::Error>>(expiry)
        })
        .await;
    let expiry = expiry?;
    let marker = format!(
        "SEAM_EVIDENCE appearance_owner_observed session={} owner_us=",
        uuid_text(&expiry.session)
    );
    let first_due = server_lines()?
        .lines()
        .filter_map(|line| line.strip_prefix(&marker))
        .map(str::parse::<u64>)
        .find(|sample| {
            sample
                .as_ref()
                .map_or(true, |sample| *sample >= expiry.expires_us)
        })
        .transpose()?;
    if first_due != Some(expiry.observed_us) {
        return Err(format!(
            "C17c missed first owner projection at expiry: first={first_due:?} wire={expiry:?}"
        )
        .into());
    }
    let expiry_frames = expiry_frames.ok_or("C17c expiry transcript exceeded capture bound")?;
    let expiry_commands = expiry_commands.ok_or("C17c expiry commands exceeded capture bound")?;
    let final_mana = audit_frames(
        &expiry_frames,
        &expiry.capabilities,
        expiry.admission_sequence,
        carried,
        &expiry.mapping_sequences,
        VitalsAudit::Idle {
            mana: cast.mana,
            soul: cast.soul,
            regeneration: Some((expiry.session, expiry.rebase_us)),
        },
    )
    .await?;

    let (final_session, final_frames) = native_session::capture_server_frames(async {
        let mut fresh = connect_character(&scope, 0x31, 0).await?;
        let session = fresh.join_snapshot().game_session_id;
        if [*seed_session.as_bytes(), cast.session, expiry.session].contains(session.as_bytes()) {
            return Err("C17c expired relog reused a session".into());
        }
        let client = fresh.session_mut();
        check_player(client, final_mana, cast.soul, &citizen(cast.baseline_look_type))?;
        let (mana, snapshot) = committed_conditions(&scope).await?;
        if mana != Some(i32::try_from(final_mana)?)
            || snapshot["conditions"] != serde_json::json!([])
            || starter_look(&scope).await? != cast.baseline_look_type
            || committed_inventory(&scope).await? != custody
        {
            return Err(format!(
                "C17c expired durable state differs: mana={mana:?} conditions={snapshot}"
            )
            .into());
        }
        evidence(&format!(
            "C17C_EXPIRED_RELOG session={} mana={final_mana} soul={} outfit={} conditions=empty custody=exact",
            uuid_text(session.as_bytes()), cast.soul, cast.baseline_look_type
        ));
        let admission = client.last_server_sequence();
        let capabilities = client.selected_capabilities().to_vec();
        harness_support::asserted_logout(&mut fresh, scope.url).await?;
        Ok::<_, Box<dyn std::error::Error>>((admission, capabilities))
    })
    .await;
    let (admission, capabilities) = final_session?;
    audit_frames(
        &final_frames.ok_or("C17c final transcript exceeded capture bound")?,
        &capabilities,
        admission,
        carried,
        &[],
        VitalsAudit::Idle {
            mana: final_mana,
            soul: cast.soul,
            regeneration: None,
        },
    )
    .await?;

    let root = PathBuf::from(required("E2E_ALL_CAPTURE_DIR")?);
    let observed = serde_json::to_vec(&(scope.characters[0], &cast, &expiry))?;
    let output = [
        ("server", "server.wire", frames.as_slice()),
        ("commands", "commands.wire", commands.as_slice()),
        (
            "expiry_server",
            "expiry-server.wire",
            expiry_frames.as_slice(),
        ),
        (
            "expiry_commands",
            "expiry-commands.wire",
            expiry_commands.as_slice(),
        ),
        ("observed", "observed.json", observed.as_slice()),
    ];
    use sha2::{Digest, Sha256};
    let mut digests = Vec::new();
    for (label, name, bytes) in output {
        capture_file(&root, &format!("c17c-{name}"), bytes)?;
        let digest = Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        digests.push(format!("{label}={digest}"));
    }
    evidence(&format!("C17C_CAPTURE {}", digests.join(" ")));
    Ok(format!(
        "look=21_0_0_0_0_0 sequence={}",
        cast.result_sequence
    ))
}

fn citizen(look_type: u32) -> Look {
    Look::Outfit {
        look_type,
        colours: [0; 4],
        addons: 0,
    }
}

fn own_binding<S: SessionStream>(client: &Session<S>) -> TestResult<appearance::Binding> {
    let own = client
        .world_entities()
        .ok_or("C17c entities absent")?
        .own_identity();
    let raw = client
        .gated_snapshot(appearance::STATE_DOMAIN_APPEARANCE)
        .ok_or("C17c appearance snapshot absent")?;
    appearance::Snapshot::decode(&raw.payload)
        .map_err(|error| format!("C17c appearance snapshot: {error:?}"))?
        .bindings
        .into_iter()
        .find(|binding| &binding.entity.identity == own)
        .ok_or_else(|| "C17c own appearance binding absent".into())
}

fn visible_look<S: SessionStream>(
    client: &Session<S>,
    entity: appearance::EntityRef,
) -> Option<Look> {
    client
        .visible_appearances()
        .into_iter()
        .find(|entry| entry.entity.entity == entity)
        .and_then(|entry| entry.look)
}

fn check_player<S: SessionStream>(
    client: &Session<S>,
    mana: u32,
    soul: u32,
    look: &Look,
) -> TestResult<appearance::Binding> {
    let binding = own_binding(client)?;
    if &binding.look != look || visible_look(client, binding.entity).as_ref() != Some(look) {
        return Err(
            format!("C17c unexpected admission appearance: {binding:?} expected={look:?}").into(),
        );
    }
    let vitals = client
        .actor_vitals()
        .ok_or("C17c admission vitals absent")?;
    if (
        vitals.health,
        vitals.max_health,
        vitals.mana,
        vitals.max_mana,
        vitals.soul,
    ) != (260, 260, mana, 540, soul)
    {
        return Err(format!("C17c unexpected admission vitals: {vitals:?}").into());
    }
    check_starter(client)?;
    Ok(binding)
}

async fn observe_expiry<S: SessionStream>(
    client: &mut Session<S>,
    cast: &CastEvidence,
    rebase_us: u64,
    expires_us: u64,
) -> TestResult<ExpiryEvidence> {
    let admission_sequence = client.last_server_sequence();
    let initial = check_player(client, cast.mana, cast.soul, &RAT)?;
    if initial.owner_time_us >= expires_us {
        return Err(
            format!("C17c rat appeared after its deadline: {initial:?}, due={expires_us}").into(),
        );
    }
    evidence(&format!(
        "C17C_RELOG session={} rat_us={} expires_us={expires_us}",
        uuid_text(client.join_snapshot().game_session_id.as_bytes()),
        initial.owner_time_us
    ));
    let deadline = tokio::time::Instant::now()
        + Duration::from_micros(expires_us - initial.owner_time_us)
        + Duration::from_secs(5);
    verdict::Harness::global().bounded_wait(deadline, "illusion-expiry");
    let original = citizen(cast.baseline_look_type);
    let mut previous = initial.clone();
    let mut mappings = Vec::new();
    loop {
        if let Some(delta) = client.raw_appearance_deltas().get(mappings.len()) {
            let mapping = appearance::Mappings::decode(&delta.payload)
                .map_err(|error| format!("C17c expiry mapping: {error:?}"))?;
            let [binding] = mapping.upserts.as_slice() else {
                return Err(format!("C17c unexpected expiry mapping: {mapping:?}").into());
            };
            let expected_look = if binding.owner_time_us < expires_us {
                &RAT
            } else {
                &original
            };
            if delta.delta_type != appearance::DELTA_TYPE_APPEARANCE_MAPPINGS
                || !mapping.forgets.is_empty()
                || binding.context != initial.context
                || binding.entity != initial.entity
                || binding.appearance_ref != initial.appearance_ref
                || binding.selection_revision != initial.selection_revision
                || binding.forge_stacks != initial.forge_stacks
                || binding.owner_time_us <= previous.owner_time_us
                || binding.root_revision < previous.root_revision
                || binding.condition_revision < previous.condition_revision
                || &binding.look != expected_look
                || visible_look(client, initial.entity).as_ref() != Some(expected_look)
            {
                return Err(format!(
                    "C17c incorrect expiry binding: {binding:?} expires_us={expires_us}"
                )
                .into());
            }
            mappings.push(delta.server_sequence);
            if binding.look == original {
                evidence(&format!(
                    "C17C_EXPIRED session={} server_sequence={} expires_us={expires_us} observed_us={}",
                    uuid_text(client.join_snapshot().game_session_id.as_bytes()),
                    delta.server_sequence,
                    binding.owner_time_us
                ));
                return Ok(ExpiryEvidence {
                    session: *client.join_snapshot().game_session_id.as_bytes(),
                    admission_sequence,
                    capabilities: client.selected_capabilities().to_vec(),
                    mapping_sequences: mappings,
                    mapping_sequence: delta.server_sequence,
                    expires_us,
                    observed_us: binding.owner_time_us,
                    rebase_us,
                });
            }
            // A root/condition revision may be republished while the same rat remains
            // visible. An identical duplicate mapping is an unexpected publication.
            if binding.root_revision == previous.root_revision
                && binding.condition_revision == previous.condition_revision
            {
                return Err(format!("C17c duplicate unchanged rat mapping: {binding:?}").into());
            }
            previous = binding.clone();
        }
        if visible_look(client, initial.entity).as_ref() != Some(&RAT) {
            return Err("C17c rat appearance changed without an expiry mapping".into());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(
                format!("C17c expiry mapping missing after owner deadline {expires_us}").into(),
            );
        }
        client
            .service_liveness_frame(Duration::from_millis(100))
            .await?;
        // The client has applied these events. The untouched wire capture is audited
        // separately for every publication, including the frames read during logout.
        drop(client.take_events());
    }
}

async fn speak_rat<S: SessionStream>(
    client: &mut Session<S>,
) -> TestResult<(native_session::ChatOutcome, chat::ChatPanel)> {
    let mut panel = chat::ChatPanel {
        selected: true,
        text: WORDS.into(),
        ..Default::default()
    };
    panel.console.temporary_on();
    let intent = chat::request(&mut panel, chat::Mode::Say, "")
        .ok_or("C17c shipped chat composer refused the spell speech")?;
    let outcome = client.chat(&intent).await?;
    chat::apply_result(&mut panel, &outcome);
    Ok((outcome, panel))
}

async fn cast_rat<S: SessionStream>(
    client: &mut Session<S>,
    baseline_look_type: u32,
) -> TestResult<CastEvidence> {
    let admission_sequence = client.last_server_sequence();
    prepared_stats(client).await?;
    let baseline = own_binding(client)?;
    let revision = client
        .gated_snapshot(appearance::STATE_DOMAIN_APPEARANCE)
        .ok_or("C17c appearance snapshot absent")?
        .revision;
    let exact_look = citizen(baseline_look_type);
    if baseline.look != exact_look
        || visible_look(client, baseline.entity).as_ref() != Some(&exact_look)
    {
        return Err(format!("C17c incorrect Citizen baseline: {baseline:?}").into());
    }
    check_starter(client)?;
    let before = *client.actor_vitals().ok_or("C17c pre-cast vitals absent")?;
    // Global Formulae: 150 HP and Sorcerer level scaling; the fresh character starts full.
    if (
        before.health,
        before.max_health,
        before.mana,
        before.max_mana,
    ) != (260, 260, 540, 540)
    {
        return Err(format!("C17c incorrect level-23 starting vitals: {before:?}").into());
    }
    let expected_mana = before
        .mana
        .checked_sub(MANA_COST)
        .ok_or("C17c seeded mana below cost")?;
    let (cast, panel) = speak_rat(client).await?;
    if cast.status != CommandStatus::Accepted
        || cast.disposition != ChatDisposition::Ok
        || cast.wait_seconds != 0
        || panel.pending
        || panel.feedback.is_some()
    {
        return Err(format!(
            "illusion cast refused command={} server_sequence={} status={:?} disposition={:?}",
            cast.command_id, cast.result_server_sequence, cast.status, cast.disposition
        )
        .into());
    }
    // Send the second speech immediately. Reading its result also applies every
    // preceding delta through Session's normal command reader.
    let (repeat, panel) = speak_rat(client).await?;
    evidence(&format!(
        "C17C_REPEAT session={} command={} server_sequence={} status={:?} disposition={:?} wait_seconds={}",
        uuid_text(client.join_snapshot().game_session_id.as_bytes()),
        repeat.command_id,
        repeat.result_server_sequence,
        repeat.status,
        repeat.disposition,
        repeat.wait_seconds
    ));
    let feedback = format!("Wait {} seconds before speaking", repeat.wait_seconds);
    if repeat.command_id != cast.command_id + 1
        || repeat.status != CommandStatus::Accepted
        || repeat.disposition != ChatDisposition::Exhausted
        || !(1..=2).contains(&repeat.wait_seconds)
        || panel.pending
        || panel.feedback.as_deref() != Some(feedback.as_str())
    {
        return Err(format!(
            "C17c immediate repeat did not report the spell cooldown: {repeat:?} panel={:?}",
            panel.feedback
        )
        .into());
    }
    let mut expected = before;
    expected.mana = expected_mana;
    let delta = client
        .raw_appearance_deltas()
        .front()
        .ok_or("C17c cast appearance was absent before the repeat response")?;
    let mapping = appearance::Mappings::decode(&delta.payload)
        .map_err(|error| format!("C17c malformed first mapping: {error:?}"))?;
    if delta.server_sequence <= cast.result_server_sequence
        || delta.server_sequence >= repeat.result_server_sequence
        || delta.base_revision != revision
        || delta.delta_type != appearance::DELTA_TYPE_APPEARANCE_MAPPINGS
        || !mapping.forgets.is_empty()
        || !matches!(mapping.upserts.as_slice(), [binding]
            if binding.entity == baseline.entity
                && binding.appearance_ref == baseline.appearance_ref
                && binding.look == RAT)
        || visible_look(client, baseline.entity) != Some(RAT)
        || client.actor_vitals() != Some(&expected)
    {
        return Err(format!("C17c wrong initial mapping or debit: {mapping:?}").into());
    }
    let mapping_sequence = delta.server_sequence;
    Ok(CastEvidence {
        session: *client.join_snapshot().game_session_id.as_bytes(),
        admission_sequence,
        capabilities: client.selected_capabilities().to_vec(),
        baseline_look_type,
        command_id: cast.command_id,
        result_sequence: cast.result_server_sequence,
        repeat_command: repeat.command_id,
        repeat_sequence: repeat.result_server_sequence,
        wait_seconds: repeat.wait_seconds,
        mapping_sequence,
        last_sequence: client.last_server_sequence(),
        mana_before: before.mana,
        mana: expected_mana,
        soul: before.soul,
    })
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    match verdict::indexed_timeout(Duration::from_secs(270), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(observed)) => evidence(&format!(
            "C17C_LIVE status=PASS seconds={:.3} evidence={}",
            started.elapsed().as_secs_f64(),
            observed.replace(' ', "_")
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=C17c.client status=FAIL evidence={}",
            error.to_string().replace(' ', "_")
        )),
        Err(_) => evidence("e2e_all scenario=C17c.client status=FAIL evidence=timeout"),
    }
}

async fn starter_look(scope: &SeamClients<'_>) -> TestResult<u32> {
    use sqlx::Connection;
    let mut db = sqlx::PgConnection::connect(scope.url).await?;
    let sex: i16 = sqlx::query_scalar(
        "SELECT r.sex FROM game_character_roots r
         LEFT JOIN game_character_appearance a USING(character_id)
         WHERE r.character_id=encode($1,'hex')::uuid AND a.character_id IS NULL",
    )
    .bind(scope.characters[0].as_slice())
    .fetch_one(&mut db)
    .await?;
    // Citizen is the starter appearance. Tibia uses separate female and male sprites.
    match sex {
        1 => Ok(136),
        2 => Ok(128),
        _ => Err(format!("C17c unexpected starter sex: {sex}").into()),
    }
}

fn check_starter<S: SessionStream>(client: &Session<S>) -> TestResult {
    let index = provisioning::item_index()?;
    use oteryn_protocol_oteryn::item_view::EquipmentSlot::*;
    let reference = |id| provisioning::item_reference(&index, id);
    // Newhaven starter-r1 is project-specific. Pin the established Sorcerer kit, independently
    // of the grant that produced it. These are Tibia item IDs, translated only to wire refs.
    let expected = starter_inventory::StarterLoadout {
        backpack: reference(2854)?,
        entries: [
            (266, 2),
            (268, 10),
            (3003, 1),
            (3031, 50),
            (3457, 1),
            (3578, 1),
            (21351, 1),
        ]
        .into_iter()
        .map(|(id, count)| Ok((reference(id)?, count)))
        .collect::<TestResult<_>>()?,
        equipment: [
            (Head, 3355),
            (Armor, 3561),
            (RightHand, 21348),
            (LeftHand, 21400),
            (Legs, 3559),
            (Feet, 3552),
            (Ammo, 34017),
        ]
        .into_iter()
        .map(|(slot, id)| Ok((slot, reference(id)?, 1)))
        .collect::<TestResult<_>>()?,
    };
    starter_inventory::check_starter(
        client.inventory().ok_or("C17c starter inventory absent")?,
        &expected,
    )
}

type Custody = Vec<(String, String, i64, serde_json::Value)>;

async fn committed_inventory(scope: &SeamClients<'_>) -> TestResult<Custody> {
    use sqlx::Connection;
    let mut db = sqlx::PgConnection::connect(scope.url).await?;
    let records: Vec<(String, String, i64, serde_json::Value, bool)> = sqlx::query_as(
        "WITH RECURSIVE roots(item_instance_id, location) AS (
           SELECT item_instance_id,to_jsonb(b) FROM game_item_container_slots b
           WHERE character_id=encode($1,'hex')::uuid
           UNION ALL
           SELECT item_instance_id,to_jsonb(e) FROM game_character_equipment_slots e
           WHERE character_id=encode($1,'hex')::uuid
         ), items(item_instance_id, location) AS (
           SELECT item_instance_id,location FROM roots
           UNION ALL
           SELECT child.item_instance_id,child.location FROM items
           JOIN (
             SELECT item_instance_id,parent_item_instance_id,to_jsonb(e) AS location
             FROM game_item_container_entries e
             UNION ALL
             SELECT item_instance_id,parent_item_instance_id,to_jsonb(e)
             FROM game_item_nested_entries e
           ) child ON child.parent_item_instance_id=items.item_instance_id
         ) CYCLE item_instance_id SET cycle USING path
         SELECT i.item_instance_id::text,i.definition_production_key,i.quantity,
                jsonb_build_array(items.location,to_jsonb(i)),items.cycle FROM items
         JOIN game_item_instances i USING(item_instance_id)
         ORDER BY i.item_instance_id",
    )
    .bind(scope.characters[0].as_slice())
    .fetch_all(&mut db)
    .await?;
    records
        .into_iter()
        .map(|(id, key, quantity, state, cycle)| {
            if cycle {
                return Err(format!("C17c inventory containment cycle at {id}").into());
            }
            Ok((id, key, quantity, state))
        })
        .collect()
}

fn carried_weight(custody: &Custody) -> TestResult<u64> {
    // Global item weights in centi-ounces. Crystal 201189f8 supplies the legacy
    // Newhaven items absent from the Global catalogue.
    const WEIGHTS: [(u32, u64); 15] = [
        (266, 270),
        (268, 270),
        (2854, 1800),
        (3003, 1800),
        (3031, 10),
        (3355, 2200),
        (3457, 3500),
        (3552, 900),
        (3559, 1800),
        (3561, 2400),
        (3578, 520),
        (21348, 1500),
        (21351, 210),
        (21400, 1400),
        (34017, 500),
    ];
    custody
        .iter()
        .try_fold(0_u64, |sum, (_, key, quantity, _)| {
            let id = key
                .strip_prefix("oteryn:item.tibia.i")
                .ok_or("C17c unexpected starter definition")?
                .parse::<u32>()?;
            let weight = WEIGHTS
                .iter()
                .find_map(|(item, weight)| (*item == id).then_some(*weight))
                .ok_or_else(|| format!("C17c unexpected carried item {key}"))?;
            Ok(sum + u64::try_from(*quantity)? * weight)
        })
}

enum VitalsAudit<'a> {
    Cast(&'a CastEvidence),
    Idle {
        mana: u32,
        soul: u32,
        regeneration: Option<([u8; 16], u64)>,
    },
}

/// Inspect every original application frame, including those consumed inside logout.
async fn audit_frames(
    mut frames: &[u8],
    capabilities: &[u32],
    admission: u64,
    carried: u64,
    mapping_sequences: &[u64],
    phase: VitalsAudit<'_>,
) -> TestResult<u32> {
    use oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity;
    use oteryn_protocol_oteryn::{
        MessageType, actor_spell, container_tree, decode_state_delta, decode_wire_envelope,
        item_view,
    };
    // D1199, 600 oz at level 1 plus 10 oz per Sorcerer level.
    let mut capacity = harness_support::CapacityAssertions::new(
        capabilities,
        InventoryCapacity::from_carried(82_000, carried)
            .ok_or("C17c capacity baseline overflow")?,
        carried,
        admission + 1,
    )?;
    let (cast, mut mana, soul, regeneration) = match phase {
        VitalsAudit::Cast(cast) => (Some(cast), cast.mana, cast.soul, None),
        VitalsAudit::Idle {
            mana,
            soul,
            regeneration,
        } => (None, mana, soul, regeneration),
    };
    let mut last_credit_us = regeneration.map(|(_, rebase_us)| rebase_us);
    let mut credits = match regeneration {
        Some((session, _)) => periodic_mana(&server_lines()?, &session)?,
        None => Default::default(),
    };
    let mut snapshot_committed = false;
    let mut debit = None;
    let mut results = Vec::new();
    let mut mappings = Vec::new();
    while !frames.is_empty() {
        let bytes = native_session::read_frame(&mut frames).await?;
        let envelope = decode_wire_envelope(&bytes)?;
        let sequence = envelope.server_sequence();
        match envelope.message_type() {
            kind @ (MessageType::SnapshotBegin
            | MessageType::SnapshotChunk
            | MessageType::SnapshotCommit) => {
                if snapshot_committed {
                    return Err(format!(
                        "C17c unexpected replacement snapshot {kind:?} at {sequence}"
                    )
                    .into());
                }
                snapshot_committed = kind == MessageType::SnapshotCommit;
            }
            MessageType::CommandResult => results.push(sequence),
            MessageType::StateDelta => {
                let delta = decode_state_delta(envelope.payload())?;
                capacity.observe_delta(delta, sequence, &mut None)?;
                match delta.domain_id {
                    actor_spell::STATE_DOMAIN_ACTOR_VITALS => {
                        let vitals = actor_spell::decode_actor_vitals(delta.payload)
                            .map_err(|error| format!("C17c invalid vitals: {error:?}"))?;
                        let expected_mana = if let Some(cast) = cast {
                            if debit.replace(sequence).is_some()
                                || sequence != cast.result_sequence + 1
                            {
                                return Err(
                                    format!("C17c unexpected debit frame at {sequence}").into()
                                );
                            }
                            mana
                        } else {
                            match (vitals.mana == mana, credits.remove(&delta.new_revision)) {
                                (true, None) => mana,
                                (false, Some(sample)) => {
                                    let previous = last_credit_us.ok_or("C17c missing regeneration anchor")?;
                                    let expected = due_mana_credit(mana, previous, sample)?;
                                    last_credit_us = Some(sample.owner_us);
                                    expected
                                }
                                _ => return Err(format!(
                                    "C17c mana change and owner evidence disagree at {sequence}: {vitals:?}"
                                ).into()),
                            }
                        };
                        if (
                            vitals.health,
                            vitals.max_health,
                            vitals.mana,
                            vitals.max_mana,
                            vitals.soul,
                            vitals.harmony,
                            vitals.serene,
                        ) != (260, 260, expected_mana, 540, soul, 0, false)
                        {
                            return Err(format!(
                                "C17c incorrect vitals at {sequence}: expected mana={expected_mana} got {vitals:?}"
                            ).into());
                        }
                        mana = expected_mana;
                    }
                    item_view::STATE_DOMAIN_CHARACTER_INVENTORY
                    | item_view::STATE_DOMAIN_OPEN_CONTAINER
                    | container_tree::STATE_DOMAIN_CONTAINER_VIEWS => {
                        return Err(format!("C17c collateral inventory delta at {sequence}").into());
                    }
                    appearance::STATE_DOMAIN_APPEARANCE => mappings.push(sequence),
                    _ => {}
                }
            }
            MessageType::ServerAccepted | MessageType::LivenessProbe => {}
            kind => return Err(format!("C17c unexpected wire frame {kind:?} at {sequence}").into()),
        }
    }
    capacity.require_admission()?;
    let results_match = match (cast, results.as_slice()) {
        (Some(cast), [stats, accepted, refused, logout]) => {
            *stats < *accepted
                && *accepted == cast.result_sequence
                && *refused == cast.repeat_sequence
                && cast.mapping_sequence < *refused
                && *refused < *logout
        }
        (None, [_logout]) => true,
        _ => false,
    };
    if !snapshot_committed
        || mappings != mapping_sequences
        || !results_match
        || debit.is_some() != cast.is_some()
    {
        return Err(format!("C17c incorrect transcript: snapshot={snapshot_committed} debit={debit:?} results={results:?} mappings={mappings:?}").into());
    }
    if !credits.is_empty() {
        return Err(format!("C17c unpublished periodic mana revisions: {credits:?}").into());
    }
    Ok(mana)
}

#[derive(Clone, Copy, Debug)]
struct ManaCredit {
    owner_us: u64,
    food_ms: u64,
    mana_phase_ms: u64,
}

fn periodic_mana(
    log: &str,
    session: &[u8; 16],
) -> TestResult<std::collections::BTreeMap<u64, ManaCredit>> {
    let prefix = format!(
        "SEAM_EVIDENCE periodic_mana session={} revision=",
        uuid_text(session)
    );
    let mut result = std::collections::BTreeMap::new();
    for line in log.lines().filter_map(|line| line.strip_prefix(&prefix)) {
        let (revision, values) = line
            .split_once(" owner_us=")
            .ok_or("C17c missing mana owner time")?;
        let (owner_us, values) = values
            .split_once(" food_ms=")
            .ok_or("C17c missing mana food phase")?;
        let (food_ms, mana_phase_ms) = values
            .split_once(" mana_phase_ms=")
            .ok_or("C17c missing mana clock phase")?;
        let sample = ManaCredit {
            owner_us: owner_us.parse()?,
            food_ms: food_ms.parse()?,
            mana_phase_ms: mana_phase_ms.parse()?,
        };
        if result.insert(revision.parse()?, sample).is_some() {
            return Err(format!("C17c duplicate mana revision {revision}").into());
        }
    }
    Ok(result)
}

fn due_mana_credit(mana: u32, previous_us: u64, sample: ManaCredit) -> TestResult<u32> {
    // Global unfed Sorcerer: 2 mana per six seconds.
    // Tibia Fandom Calculator/Mana Per Second and Tibia news 8541/8543.
    if sample.food_ms != 0
        || sample.mana_phase_ms != 5_000
        || sample
            .owner_us
            .checked_sub(previous_us)
            .is_none_or(|elapsed| elapsed < 6_000_000)
        || mana >= 540
    {
        return Err(format!(
            "C17c mana credit was not due: previous_us={previous_us}, sample={sample:?}"
        )
        .into());
    }
    Ok((mana + 2).min(540))
}

fn exact_outfit_checkpoint(cast_us: u64, checkpoint_us: u64, elapsed: u64, remaining: u64) -> bool {
    // Spell application starts on the millisecond boundary of the cast owner turn.
    let started_us = cast_us / 1_000 * 1_000;
    checkpoint_us.checked_sub(started_us) == Some(elapsed)
        && DURATION_US.checked_sub(elapsed) == Some(remaining)
        && remaining > 0
}

fn server_lines() -> TestResult<String> {
    Ok(std::fs::read_to_string(required(
        "NODE_BOOT_ASSERTED_LOGOUT_LOG",
    )?)?)
}

fn server_time(marker: &str) -> TestResult<u64> {
    let node_log = server_lines()?;
    let mut timestamps = node_log
        .lines()
        .filter_map(|line| line.strip_prefix(marker));
    match (timestamps.next(), timestamps.next()) {
        (Some(timestamp), None) => Ok(timestamp.parse()?),
        _ => Err(format!("C17c expected one server timestamp for {marker}").into()),
    }
}

async fn committed_conditions(
    scope: &SeamClients<'_>,
) -> TestResult<(Option<i32>, serde_json::Value)> {
    use sqlx::Connection;
    let mut db = sqlx::PgConnection::connect(scope.url).await?;
    Ok(sqlx::query_as(
        "SELECT p.mana,c.snapshot FROM game_character_last_positions p
         JOIN game_character_condition_snapshots c USING(character_id)
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(scope.characters[0].as_slice())
    .fetch_one(&mut db)
    .await?)
}

async fn assert_committed_cast(scope: &SeamClients<'_>, cast: &CastEvidence) -> TestResult<u64> {
    use sqlx::Connection;
    let mut db = sqlx::PgConnection::connect(scope.url).await?;
    let (cost, operations): (serde_json::Value, i32) = sqlx::query_as(
        "SELECT convert_from(cost,'UTF8')::jsonb,operation_count
         FROM game_spell_item_receipts WHERE game_session_id=encode($1,'hex')::uuid
           AND character_id=encode($2,'hex')::uuid AND command_id=$3::text::numeric
           AND spell_production_key='candidate:spell/creature_illusion'",
    )
    .bind(cast.session.as_slice())
    .bind(scope.characters[0].as_slice())
    .bind(cast.command_id.to_string())
    .fetch_one(&mut db)
    .await?;
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_spell_item_receipts WHERE game_session_id=encode($1,'hex')::uuid",
    )
    .bind(cast.session.as_slice())
    .fetch_one(&mut db)
    .await?;
    let (mana, snapshot) = committed_conditions(scope).await?;
    if count != 1
        || operations != 0
        || cost["mana_before"].as_u64() != Some(u64::from(cast.mana_before))
        || cost["mana_after"].as_u64() != Some(u64::from(cast.mana))
        || cost["soul_before"].as_u64() != Some(u64::from(cast.soul))
        || cost["soul_after"].as_u64() != Some(u64::from(cast.soul))
        || mana != Some(i32::try_from(cast.mana)?)
    {
        return Err(format!("C17c committed resources differ: mana={mana:?} cost={cost}").into());
    }
    let session = uuid_text(&cast.session);
    let cast_us = server_time(&format!(
        "SEAM_EVIDENCE parameter_cast_committed session={session} command={} cast_us=",
        cast.command_id,
    ))?;
    let refused_us = server_time(&format!(
        "SEAM_EVIDENCE parameter_cast_refused session={session} command={} spell=candidate:spell/creature_illusion gate=prepare disposition=CoolingDown refused_us=",
        cast.repeat_command,
    ))?;
    let due = cast_us
        .checked_add(COOLDOWN_US)
        .ok_or("C17c cooldown overflow")?;
    let reply_us = server_time(&format!(
        "SEAM_EVIDENCE spell_cooldown_reply session={session} command={} reply_us=",
        cast.repeat_command,
    ))?;
    if !(cast_us..due).contains(&refused_us)
        || reply_us < refused_us
        || due.saturating_sub(reply_us).div_ceil(1_000_000).max(1) != u64::from(cast.wait_seconds)
    {
        return Err(format!("C17c refusal outside exact cooldown: cast_us={cast_us} refused_us={refused_us} reply_us={reply_us} due={due}").into());
    }
    evidence(&format!(
        "C17C_COOLDOWN session={session} command={} server_sequence={} cast_us={cast_us} refused_us={refused_us} reply_us={reply_us} due_us={due}",
        cast.repeat_command, cast.repeat_sequence
    ));
    let node_log = server_lines()?;
    let source = format!(
        "SEAM_EVIDENCE spoken_spell_visibility session={session} command={} after={} through=",
        cast.command_id,
        cast.result_sequence + 1
    );
    let mut publications = node_log
        .lines()
        .filter_map(|line| line.strip_prefix(&source));
    let through = publications
        .next()
        .ok_or("C17c cast publication missing")?
        .parse::<u64>()?;
    if publications.next().is_some()
        || !(cast.result_sequence + 2..=through).contains(&cast.mapping_sequence)
        || through >= cast.repeat_sequence
    {
        return Err(format!(
            "C17c cast mapping was not published by the cast command: {cast:?} through={through}"
        )
        .into());
    }
    let cooldowns = cost["cooldowns_after"]
        .as_array()
        .ok_or("C17c cooldowns absent")?;
    let [group, spell] = cooldowns.as_slice() else {
        return Err(format!("C17c expected exactly two cooldowns: {cooldowns:?}").into());
    };
    if cost["cooldowns_before"] != serde_json::json!([])
        || group[0] != "group:support"
        || group[1].as_u64() != Some(due)
        || spell[0] != "spell:candidate:spell/creature_illusion"
        || spell[1].as_u64() != Some(due)
    {
        return Err(format!(
            "C17c incorrect committed cooldown: cast_us={cast_us} cooldowns={cooldowns:?}"
        )
        .into());
    }
    let conditions = snapshot["conditions"]
        .as_array()
        .ok_or("C17c conditions absent")?;
    let [condition] = conditions.as_slice() else {
        return Err(format!("C17c expected only the illusion condition: {conditions:?}").into());
    };
    let remaining = condition["ends_at"]
        .as_u64()
        .ok_or("C17c outfit end absent")?;
    let elapsed = condition["elapsed_before_start"]
        .as_u64()
        .ok_or("C17c outfit age absent")?;
    let checkpoint_us = server_time(&format!(
        "SEAM_EVIDENCE condition_outfit_checkpoint session={session} checkpoint_us="
    ))?;
    if condition["definition"]["key"] != "spell.temporary.outfit"
        || condition["definition"]["values"]["Outfit"]["look_type"] != 21
        || condition["definition"]["values"]["Outfit"]["duration_ms"].as_u64()
            != Some(DURATION_US / 1_000)
        || !exact_outfit_checkpoint(cast_us, checkpoint_us, elapsed, remaining)
    {
        return Err(format!("C17c incorrect committed illusion: {condition}").into());
    }
    Ok(remaining)
}

#[test]
fn c17c_rejects_early_expiry_and_unearned_mana() {
    assert!(exact_outfit_checkpoint(
        1_000_999,
        2_000_000,
        1_000_000,
        179_000_000
    ));
    assert!(!exact_outfit_checkpoint(
        1_000_999,
        2_000_000,
        31_000_000,
        149_000_000
    ));
    let mut sample = ManaCredit {
        owner_us: 6_999_999,
        food_ms: 0,
        mana_phase_ms: 5_000,
    };
    assert!(due_mana_credit(440, 1_000_000, sample).is_err());
    sample.owner_us += 1;
    assert_eq!(due_mana_credit(440, 1_000_000, sample).unwrap(), 442);
    assert!(due_mana_credit(442, sample.owner_us, sample).is_err());
    sample.mana_phase_ms = 4_000;
    assert!(due_mana_credit(440, 1_000_000, sample).is_err());
}
