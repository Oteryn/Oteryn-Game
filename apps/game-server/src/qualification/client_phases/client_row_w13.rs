//! W13 daily spotlight captures and production client replay.
use super::*;
use oteryn_dev_client::client_ui::daily_boost::{self, DailyBoostPanel};
use oteryn_protocol_oteryn::daily_boost as wire;
use std::path::PathBuf;

fn capture(root: &Path, name: &str, bytes: &[u8]) -> TestResult {
    use std::io::Write;

    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(root.join(name))?;
    file.write_all(bytes)?;
    Ok(())
}

type Reply = oteryn_dev_client::client_runtime::raw_feature::GatedCommandResult;

use oteryn_dev_client::native_session::{self, Session, SessionStream};

const FRAME_FILES: [&str; 4] = [
    "w13-initial.wire",
    "w13-initial.commands",
    "w13-relog.wire",
    "w13-relog.commands",
];

fn capture_digest(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn require_query_command(capability: u32, kind: u32, payload: &[u8]) -> TestResult {
    if (capability, kind, payload)
        != (
            wire::CAPABILITY_DAILY_BOOST_V1,
            wire::COMMAND_TYPE_DAILY_BOOST_QUERY,
            &[][..],
        )
    {
        return Err(format!("wrong daily boost panel command: capability={capability} kind={kind} payload={payload:?}").into());
    }
    Ok(())
}

fn panel_query(
    panel: &mut DailyBoostPanel,
) -> TestResult<oteryn_dev_client::client_runtime::raw_feature::FeatureCommand> {
    let command = daily_boost::request(
        panel,
        daily_boost::Intent {
            command: wire::COMMAND_TYPE_DAILY_BOOST_QUERY,
            payload: Vec::new(),
        },
    )
    .ok_or("daily boost panel did not emit a query")?;
    require_query_command(command.capability, command.kind, &command.payload)?;
    Ok(command)
}

async fn query<S: SessionStream>(
    client: &mut Session<S>,
    panel: &mut DailyBoostPanel,
    expected: &Selection,
) -> TestResult {
    let command = panel_query(panel)?;
    if daily_boost::panel_text(panel) != "Loading daily boost..." {
        return Err("daily boost panel did not display loading state".into());
    }
    let reply = client
        .gated_command(command.capability, command.kind, &command.payload)
        .await?;
    require_reply(&reply, CommandStatus::Accepted)?;
    daily_boost::apply_result(panel, &reply);
    require_global_boss_reply(panel)?;
    let names = expected_names(expected)?;
    let text = require_card_projection(&daily_boost::spotlight_cards(panel), expected, &names)?;
    if panel.pending || panel.feedback.is_some() || daily_boost::panel_text(panel) != text {
        return Err("accepted daily boost did not render the exact spotlight".into());
    }
    Ok(())
}

async fn malformed_query<S: SessionStream>(
    client: &mut Session<S>,
    panel: &mut DailyBoostPanel,
) -> TestResult {
    let before = panel.boost.clone();
    let reply = client
        .gated_command(
            wire::CAPABILITY_DAILY_BOOST_V1,
            wire::COMMAND_TYPE_DAILY_BOOST_QUERY,
            &[0],
        )
        .await?;
    require_reply(&reply, CommandStatus::Rejected)?;
    evidence(&format!(
        "W13_REFUSAL command_id={} server_sequence={} code=MalformedQuery",
        reply.command_id, reply.server_sequence
    ));
    daily_boost::apply_result(panel, &reply);
    if panel.pending
        || panel.boost != before
        || daily_boost::panel_text(panel) != "The server refused the action"
    {
        return Err("malformed query changed the spotlight or displayed incorrect feedback".into());
    }
    Ok(())
}

fn require_reply(reply: &Reply, expected: CommandStatus) -> TestResult {
    if reply.status != expected
        || (expected == CommandStatus::Rejected
            && wire::DailyBoostRefusal::decode(&reply.payload)
                != Ok(wire::DailyBoostRefusal::MalformedQuery))
    {
        return Err(format!(
            "daily boost expected {expected:?}, observed {reply:?}, refusal={:?}",
            wire::DailyBoostRefusal::decode(&reply.payload)
        )
        .into());
    }
    Ok(())
}

type Selection = (String, String, String);

fn require_unchanged(expected: &Selection, observed: &Selection, phase: &str) -> TestResult {
    if observed != expected {
        return Err(format!(
            "{phase} changed the persisted daily boost: expected {expected:?}, observed {observed:?}"
        ).into());
    }
    Ok(())
}

pub(super) async fn persisted(clients: &SeamClients<'_>) -> TestResult<Selection> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let selected = sqlx::query_as(
        "SELECT a.reset_epoch::text, b.creature_key, b.boss_key
         FROM game_world_reset_active a JOIN game_world_daily_boosts b USING (world_id, reset_epoch)
         WHERE a.world_id = encode($1, 'hex')::uuid",
    )
    .bind(clients.world.as_slice())
    .fetch_one(&mut database)
    .await?;
    database.close().await?;
    Ok(selected)
}

pub(super) type Custody = Vec<(String, String, i64, serde_json::Value)>;

pub(super) async fn committed_inventory(url: &str, character: &[u8; 16]) -> TestResult<Custody> {
    use sqlx::Connection;
    let mut db = sqlx::PgConnection::connect(url).await?;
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
    .bind(character.as_slice())
    .fetch_all(&mut db)
    .await?;
    records
        .into_iter()
        .map(|(id, key, quantity, state, cycle)| {
            if cycle {
                return Err(format!("W13 inventory containment cycle at {id}").into());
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
        // Global reduced gold coins to 0.01 oz in update 15.12.c7d92c.
        (3031, 1),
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
                .ok_or("W13 unexpected starter definition")?
                .parse::<u32>()?;
            let weight = WEIGHTS
                .iter()
                .find_map(|(item, weight)| (*item == id).then_some(*weight))
                .ok_or_else(|| format!("W13 unexpected carried item {key}"))?;
            Ok(sum + u64::try_from(*quantity)? * weight)
        })
}

async fn committed_capacity(clients: &SeamClients<'_>) -> TestResult<u64> {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let (level, vocation): (i64, String) = sqlx::query_as(
        "SELECT p.level,b.vocation FROM game_character_progression_state p
         JOIN game_character_build_state b USING(character_id)
         WHERE p.character_id=encode($1,'hex')::uuid",
    )
    .bind(clients.characters[1].as_slice())
    .fetch_one(&mut db)
    .await?;
    if vocation != "sorcerer" {
        return Err(
            format!("W13 capacity fixture requires a Sorcerer, observed {vocation}").into(),
        );
    }
    // Tibia has 600 oz at level 1. A Sorcerer gains 10 oz per level.
    Ok(59_000 + 1000 * u64::try_from(level)?)
}

async fn audit_frames(
    mut frames: &[u8],
    capabilities: &[u32],
    initial_sequence: u64,
    committed: u64,
    carried: u64,
    expected_results: usize,
) -> TestResult {
    use oteryn_protocol_oteryn::{
        MessageType, container_tree, decode_state_delta, decode_wire_envelope,
        inventory_capacity::InventoryCapacity, item_view,
    };
    let mut capacity = harness_support::CapacityAssertions::new(
        capabilities,
        InventoryCapacity::from_carried(committed, carried).ok_or("W13 capacity overflow")?,
        carried,
        initial_sequence + 1,
    )?;
    let mut results = 0;
    while !frames.is_empty() {
        let bytes = native_session::read_frame(&mut frames).await?;
        let frame = decode_wire_envelope(&bytes)?;
        match frame.message_type() {
            MessageType::CommandResult => results += 1,
            MessageType::StateDelta => {
                let delta = decode_state_delta(frame.payload())?;
                capacity.observe_delta(delta, frame.server_sequence(), &mut None)?;
                if matches!(
                    delta.domain_id,
                    item_view::STATE_DOMAIN_CHARACTER_INVENTORY
                        | item_view::STATE_DOMAIN_OPEN_CONTAINER
                        | container_tree::STATE_DOMAIN_CONTAINER_VIEWS
                ) {
                    return Err(format!(
                        "W13 collateral item delta at sequence {}",
                        frame.server_sequence()
                    )
                    .into());
                }
            }
            _ => {}
        }
    }
    capacity.require_admission()?;
    if results != expected_results {
        return Err(format!("W13 expected {expected_results} results, observed {results}").into());
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let expected = persisted(clients).await?;
    require_global_boss(&expected.2)?;
    let mut files = Vec::new();
    let mut baseline = None;
    let mut sessions = Vec::new();
    for fresh in [false, true] {
        let (attempt, server, commands) = native_session::capture_gameplay_exchange(async {
            let mut client = connect_world(clients, if fresh { 0xfb } else { 0xfa }).await?;
            let session = client.join_snapshot().game_session_id;
            let sequence = client.session_mut().last_server_sequence();
            let capabilities = client.selected_capabilities().to_vec();
            let custody = committed_inventory(clients.url, &clients.characters[1]).await?;
            let carried = carried_weight(&custody)?;
            let committed = committed_capacity(clients).await?;
            if baseline.get_or_insert_with(|| custody.clone()) != &custody {
                return Err("W13 durable inventory changed after relog".into());
            }
            let inventory = client
                .inventory()
                .cloned()
                .ok_or("W13 inventory snapshot missing")?;
            let open_container = client.open_container().cloned();
            let containers = client.session_mut().container_views().cloned();
            require_unchanged(&expected, &persisted(clients).await?, "admission")?;
            let mut panel = DailyBoostPanel {
                selected: true,
                ..Default::default()
            };
            query(client.session_mut(), &mut panel, &expected).await?;
            require_unchanged(&expected, &persisted(clients).await?, "query")?;
            if !fresh {
                malformed_query(client.session_mut(), &mut panel).await?;
                require_unchanged(&expected, &persisted(clients).await?, "malformed query")?;
            }
            if client.inventory() != Some(&inventory)
                || client.open_container() != open_container.as_ref()
                || client.session_mut().container_views() != containers.as_ref()
                || committed_inventory(clients.url, &clients.characters[1]).await? != custody
            {
                return Err("W13 read-only query altered inventory or containers".into());
            }
            harness_support::asserted_logout(&mut client, clients.url).await?;
            Ok::<_, Box<dyn std::error::Error>>((
                *session.as_bytes(),
                sequence,
                capabilities,
                committed,
                carried,
            ))
        })
        .await;
        let (session, sequence, capabilities, committed, carried) = attempt?;
        let server = server.ok_or("W13 server capture exceeded its bound")?;
        audit_frames(
            &server,
            &capabilities,
            sequence,
            committed,
            carried,
            if fresh { 2 } else { 3 },
        )
        .await?;
        if sessions.contains(&session) {
            return Err("W13 readmission reused the first session".into());
        }
        sessions.push(session);
        files.push(server);
        files.push(commands.ok_or("W13 command capture exceeded its bound")?);
    }

    let root = PathBuf::from(required("E2E_ALL_CAPTURE_DIR")?);
    let mut provenance = Vec::new();
    for (name, bytes) in FRAME_FILES.into_iter().zip(&files) {
        capture(&root, name, bytes)?;
        provenance.push(capture_digest(bytes));
    }
    let metadata = serde_json::to_vec(&(clients.characters[1], expected, sessions))?;
    capture(&root, "w13-expected.json", &metadata)?;
    provenance.push(capture_digest(&metadata));
    Ok(provenance.join(":"))
}

fn global_reference() -> serde_json::Result<serde_json::Value> {
    serde_json::from_str(include_str!(
        "../../../../../docs/reference/content-prep/w13-global-labels.json"
    ))
}

pub(super) fn require_global_boss(key: &str) -> TestResult {
    let id = key
        .strip_prefix("oteryn:creature.")
        .ok_or("invalid spotlight boss identity")?;
    if !global_reference()?["boostable_bosses"][id].is_string() {
        return Err(format!(
            "W13 boss {key} is absent from the published Global boostable-boss pool"
        )
        .into());
    }
    Ok(())
}

fn require_global_boss_reply(panel: &DailyBoostPanel) -> TestResult {
    let observed = panel
        .boost
        .as_ref()
        .ok_or("invalid accepted daily boost payload")?;
    require_global_boss(&observed.boss_key)
}

#[test]
fn wrong_committed_boss_fails_even_when_its_display_label_matches() -> TestResult {
    let wrong = (
        "42".into(),
        "oteryn:creature.braindeath".into(),
        "oteryn:creature.raging_mage".into(),
    );
    assert_eq!(expected_names(&wrong)?[1], "Raging Mage");
    assert!(require_global_boss(&wrong.2).is_err());
    let payload = wire::encode_view(&wire::DailyBoostView {
        reset_epoch: 42,
        creature_key: wrong.1,
        boss_key: wrong.2,
    })
    .map_err(|_| "could not encode wrong-boss regression reply")?;
    let mut panel = DailyBoostPanel {
        selected: true,
        ..Default::default()
    };
    panel_query(&mut panel)?;
    daily_boost::apply_result(
        &mut panel,
        &Reply {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload,
        },
    );
    assert_eq!(daily_boost::spotlight_cards(&panel)[1].name, "Raging Mage");
    assert!(require_global_boss_reply(&panel).is_err());
    assert!(require_global_boss("oteryn:creature.eradicator2").is_err());
    require_global_boss("oteryn:creature.sir_baeloc")?;
    require_global_boss("oteryn:creature.eradicator")
}

pub(super) fn expected_names(expected: &Selection) -> TestResult<[String; 2]> {
    let reference = global_reference()?;
    let canonical = |group: &str, key: &str| -> TestResult<String> {
        let id = key
            .strip_prefix("oteryn:creature.")
            .ok_or("invalid spotlight identity")?;
        reference[group][id]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| format!("missing Global {group} display name for {key}").into())
    };
    Ok([
        canonical("creatures", &expected.1)?,
        canonical("bosses", &expected.2)?,
    ])
}

fn require_card_projection(
    cards: &[daily_boost::SpotlightCard],
    expected: &Selection,
    names: &[String; 2],
) -> TestResult<String> {
    let (epoch, creature, boss) = expected;
    let epoch_value = epoch.parse::<u64>()?;
    let [creature_name, boss_name] = names;
    let [creature_card, boss_card] = cards else {
        return Err(format!("expected two spotlight cards, observed {cards:?}").into());
    };
    for (card, key, name, kind) in [
        (creature_card, creature, creature_name, "Boosted creature"),
        (boss_card, boss, boss_name, "Boosted boss"),
    ] {
        if (&card.key, &card.name, card.kind, card.reset_epoch) != (key, name, kind, epoch_value) {
            return Err(format!(
                "expected spotlight card ({key}, {name}, {kind}, {epoch_value}), observed {card:?}"
            )
            .into());
        }
    }
    Ok(format!(
        "Daily spotlight\nReset epoch: {epoch}\nBoosted creature: {creature_name}\n{creature}\nBoosted boss: {boss_name}\n{boss}\n"
    ))
}

#[test]
fn w13_audit_checks_reject_mutated_selection_and_cards() -> TestResult {
    let expected: Selection = (
        "42".into(),
        "oteryn:creature.braindeath".into(),
        "oteryn:creature.sir_baeloc".into(),
    );
    let replacement = (
        "42".into(),
        "oteryn:creature.rat".into(),
        expected.2.clone(),
    );
    for phase in [
        "initial query",
        "malformed query",
        "readmission",
        "post-relog query",
    ] {
        require_unchanged(&expected, &expected, phase)?;
        assert!(require_unchanged(&expected, &replacement, phase).is_err());
    }
    let cards = [
        daily_boost::SpotlightCard {
            kind: "Boosted creature",
            key: expected.1.clone(),
            name: "Braindeath".into(),
            reset_epoch: 42,
        },
        daily_boost::SpotlightCard {
            kind: "Boosted boss",
            key: expected.2.clone(),
            name: "Sir Baeloc".into(),
            reset_epoch: 42,
        },
    ];
    let names = expected_names(&expected)?;
    require_card_projection(&cards, &expected, &names)?;
    for index in 0..cards.len() {
        let mut wrong_name = cards.clone();
        wrong_name[index].name = "Wrong name".into();
        assert!(require_card_projection(&wrong_name, &expected, &names).is_err());
        let mut wrong_epoch = cards.clone();
        wrong_epoch[index].reset_epoch = 41;
        assert!(require_card_projection(&wrong_epoch, &expected, &names).is_err());
    }
    Ok(())
}

#[test]
fn every_local_archfoe_renders_its_global_label() -> TestResult {
    let profiles: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../content/creatures/definitions/spell-native-profiles.json"
    ))?;
    let mut checked = 0;
    for entry in profiles["records"]
        .as_array()
        .ok_or("missing creature records")?
    {
        let profile = &entry["profile"];
        let data = &profile["data"]["profile"];
        let category = data["bosstiary"]["category"]
            .as_str()
            .or_else(|| data["details"]["bosstiary"]["category"].as_str());
        if !category.is_some_and(|name| name.eq_ignore_ascii_case("archfoe")) {
            continue;
        }
        let key = profile["target"]["key"]
            .as_str()
            .ok_or("missing boss identity")?;
        let expected = ("42".into(), "oteryn:creature.braindeath".into(), key.into());
        let names = expected_names(&expected)?;
        let mut panel = DailyBoostPanel {
            selected: true,
            ..Default::default()
        };
        panel_query(&mut panel)?;
        let payload = wire::encode_view(&wire::DailyBoostView {
            reset_epoch: 42,
            creature_key: expected.1.clone(),
            boss_key: expected.2.clone(),
        })
        .map_err(|_| "encode boss coverage case")?;
        daily_boost::apply_result(
            &mut panel,
            &Reply {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload,
            },
        );
        let text =
            require_card_projection(&daily_boost::spotlight_cards(&panel), &expected, &names)?;
        assert_eq!(daily_boost::panel_text(&panel), text);
        checked += 1;
    }
    assert!(checked > 100, "expected a populated Archfoe catalogue");
    Ok(())
}

#[test]
fn w13_audit_rejects_title_cased_boss_names_and_wrong_commands() -> TestResult {
    for (key, canonical, wrong) in [
        (
            "oteryn:creature.goshnar_s_cruelty",
            "Goshnar's Cruelty",
            "Goshnar S Cruelty",
        ),
        (
            "oteryn:creature.timira_the_many_headed",
            "Timira The Many-Headed",
            "Timira The Many Headed",
        ),
    ] {
        let selection = ("42".into(), "oteryn:creature.braindeath".into(), key.into());
        let names = expected_names(&selection)?;
        assert_eq!(names[1], canonical);
        let mut panel = DailyBoostPanel {
            selected: true,
            ..Default::default()
        };
        panel_query(&mut panel)?;
        let payload = wire::encode_view(&wire::DailyBoostView {
            reset_epoch: 42,
            creature_key: selection.1.clone(),
            boss_key: selection.2.clone(),
        })
        .map_err(|_| "encode canonical-name regression input")?;
        daily_boost::apply_result(
            &mut panel,
            &Reply {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload,
            },
        );
        let mut cards = daily_boost::spotlight_cards(&panel);
        let expected_text = require_card_projection(&cards, &selection, &names)?;
        assert_eq!(daily_boost::panel_text(&panel), expected_text);
        cards[1].name = wrong.into();
        assert!(require_card_projection(&cards, &selection, &names).is_err());
    }
    let mut panel = DailyBoostPanel {
        selected: true,
        ..Default::default()
    };
    panel_query(&mut panel)?;
    for (capability, kind, payload) in [
        (150, 177, &[][..]),
        (151, 176, &[][..]),
        (151, 177, &[0][..]),
    ] {
        assert!(require_query_command(capability, kind, payload).is_err());
    }
    Ok(())
}

#[test]
#[ignore = "requires a fresh W13 live capture"]
fn e2e_w13_replays_daily_boost_selection_and_refusal() -> TestResult {
    let root = PathBuf::from(required("E2E_ALL_CAPTURE_DIR")?);
    let [server, commands, fresh_server, fresh_commands] =
        FRAME_FILES.map(|name| std::fs::read(root.join(name)));
    let (server, commands, fresh_server, fresh_commands) =
        (server?, commands?, fresh_server?, fresh_commands?);
    let metadata = std::fs::read(root.join("w13-expected.json"))?;
    let provenance = [
        &server,
        &commands,
        &fresh_server,
        &fresh_commands,
        &metadata,
    ]
    .map(|bytes| capture_digest(bytes))
    .join(":");
    if provenance != required("W13_CAPTURE_PROVENANCE")? {
        return Err("W13 replay evidence changed after capture".into());
    }
    let (character, expected, sessions): ([u8; 16], Selection, [[u8; 16]; 2]) =
        serde_json::from_slice(&metadata)?;
    require_global_boss(&expected.2)?;
    let character_id = crate::foundation::CharacterId::decode(&character)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        for (fresh, server, commands, session) in [
            (false, &server, &commands, sessions[0]),
            (true, &fresh_server, &fresh_commands, sessions[1]),
        ] {
            harness_support::replay_production_path(
                server,
                commands,
                native_session::Admission {
                    appearance_items: None,
                    schema_revision: 1,
                    character_id,
                    admission_material: b"offline-replay",
                    client_build_id: "oteryn-dev-client/world-qualification",
                    supported_capabilities: oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES,
                    deadline: Duration::from_secs(5),
                },
                async |client| {
                    if client.join_snapshot().game_session_id.as_bytes() != &session {
                        return Err("W13 replay session mismatch".into());
                    }
                    let mut panel = DailyBoostPanel {
                        selected: true,
                        ..Default::default()
                    };
                    query(client, &mut panel, &expected).await?;
                    if !fresh {
                        malformed_query(client, &mut panel).await?;
                    }
                    let outcome = client.logout().await?;
                    client.drain_through_logout(outcome).await?;
                    Ok(())
                },
            )
            .await?;
        }
        Ok::<_, Box<dyn std::error::Error>>(())
    })?;

    Ok(())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(120), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_capture scenario=W13.client status=CAPTURED evidence={observed}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=W13.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=W13.client status=FAIL evidence=timeout"),
    }
}
