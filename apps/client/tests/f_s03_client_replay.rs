use oteryn_client::play::{PlayLink, play_channel, run_session};
use oteryn_client_ui::{guild_bank::Intent as BankIntent, guild_war::Intent as WarIntent};
use oteryn_protocol_oteryn::{self as wire, guild_bank as bank, guild_war as war};
use oteryn_session::{
    Admission, Session, read_frame, test_support::wire::DomainSnapshot, write_frame,
};
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;
const DEADLINE: Duration = Duration::from_secs(10);
const DECLARING: &str = "a1030000-0000-7000-8000-000000000050";
const OPPOSING: &str = "a1030000-0000-7000-8000-00000000005a";

#[test]
fn recorded_settlement_and_ledger_pages_match_guild_panels_and_refusals_keep_the_view()
-> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async { tokio::time::timeout(DEADLINE, replay()).await? })
        })?
        .join()
        .map_err(|_| "guild panel replay panicked")?
}

async fn replay() -> Result<(), Error> {
    let (client, mut peer) = tokio::io::duplex(1 << 20);
    let caps = [
        bank::CAPABILITY_GUILD_BANK_V1,
        war::CAPABILITY_GUILD_WAR_V1,
        war::CAPABILITY_GUILD_WAR_ESCROW_V1,
        bank::CAPABILITY_GUILD_BANK_ENTRY_SOURCE_V1,
        war::CAPABILITY_GUILD_WAR_STAKES_V1,
    ];
    let (session, joined) = tokio::join!(
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"guild-replay",
                client_build_id: "f-s03",
                supported_capabilities: &caps,
                deadline: DEADLINE,
            }
        ),
        handshake(&mut peer, &caps),
    );
    joined?;
    let (link, commands, outbox) = play_channel();
    let worker = tokio::spawn(run_session(session?, commands, outbox));
    while !link.guild_bank_panel().selected || !link.guild_war_panel().stakes_selected {
        tokio::task::yield_now().await;
    }

    let declaration = recorded(DECLARATION)?;
    let declared = war::decode_guild_war_result(&declaration).map_err(debug)?;
    link.guild_war_open();
    for (field, value) in [OPPOSING, "10", "7", "3000", "5000"]
        .into_iter()
        .enumerate()
    {
        link.guild_war_edit(field, value.into());
    }
    link.guild_war_request(WarIntent::Declare);
    let payload = reply(
        &mut peer,
        1,
        war::COMMAND_TYPE_GUILD_WAR_INTENT,
        wire::CommandStatus::Accepted,
        &declaration,
    )
    .await?;
    assert_eq!(
        war::decode_guild_war_intent(&payload).map_err(debug)?,
        war::GuildWarIntent::DeclareWithStakes {
            opponent: uuid(OPPOSING)?,
            frag_limit: 10,
            duration_days: 7,
            stakes: war::GuildWarStakes {
                declaring: 3_000,
                opposing: 5_000
            },
        },
    );
    while link.guild_war_panel().pending {
        tokio::task::yield_now().await;
    }
    let war_view = link.guild_war_panel().summary;
    let war_id = hex(&declared.war);
    assert_eq!(
        war_view,
        format!(
            "War UUID: {war_id}\r\nDeclaring guild stake: 3000 gold\r\nOpposing guild stake: 5000 gold"
        )
    );

    link.guild_bank_open();
    link.guild_bank_edit(0, DECLARING.into());
    link.guild_bank_request(BankIntent::Refresh);
    let first = recorded(FIRST_PAGE)?;
    let payload = reply(
        &mut peer,
        2,
        bank::COMMAND_TYPE_GUILD_BANK_QUERY,
        wire::CommandStatus::Accepted,
        &first,
    )
    .await?;
    let guild = uuid(DECLARING)?;
    assert_eq!(
        bank::decode_guild_bank_query(&payload).map_err(debug)?,
        bank::GuildBankQuery {
            guild: Some(guild),
            before: None,
            after_claim: None,
        }
    );
    let page = bank_panel(&link).await;
    assert!(
        page.summary
            .starts_with("Personal bank: 20000\r\nGuild bank: 19000\r\nClaim: 0")
    );
    assert!(page.summary.contains("War settlement 3000 (16000 → 19000)"));
    assert!(page.summary.contains("War reserve 4000 (20000 → 16000)"));
    let next = page.next.ok_or("server-issued older cursor")?;

    link.guild_bank_request(BankIntent::Older);
    let older = recorded(OLDER_PAGE)?;
    let payload = reply(
        &mut peer,
        3,
        bank::COMMAND_TYPE_GUILD_BANK_QUERY,
        wire::CommandStatus::Accepted,
        &older,
    )
    .await?;
    assert_eq!(
        bank::decode_guild_bank_query(&payload).map_err(debug)?,
        bank::GuildBankQuery {
            guild: Some(guild),
            before: Some(next),
            after_claim: None,
        }
    );
    let older = bank_panel(&link).await;
    assert_eq!(older.next, None);
    assert!(
        older
            .summary
            .starts_with("Personal bank: 20000\r\nGuild bank: 19000\r\nClaim: 0")
    );
    assert!(older.summary.contains("Deposit"));

    link.guild_war_edit(0, war_id);
    link.guild_war_request(WarIntent::Cancel);
    reply(
        &mut peer,
        4,
        war::COMMAND_TYPE_GUILD_WAR_INTENT,
        wire::CommandStatus::Rejected,
        &[],
    )
    .await?;
    while link.guild_war_panel().pending {
        tokio::task::yield_now().await;
    }
    assert_eq!(link.guild_war_panel().summary, war_view);
    assert_eq!(
        link.guild_war_panel().feedback,
        "The server refused the guild war request"
    );

    link.guild_bank_request(BankIntent::Refresh);
    reply(
        &mut peer,
        5,
        bank::COMMAND_TYPE_GUILD_BANK_QUERY,
        wire::CommandStatus::Rejected,
        &[],
    )
    .await?;
    let refused = bank_panel(&link).await;
    assert_eq!(
        refused.feedback,
        "The server refused the guild bank request"
    );
    assert_eq!(refused.summary, older.summary);
    assert_eq!(refused.next, older.next);
    worker.abort();
    Ok(())
}

async fn handshake(peer: &mut DuplexStream, caps: &[u32]) -> Result<(), Error> {
    use oteryn_session::test_support::wire as fixture;
    read_frame(peer).await?;
    write_frame(
        peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(1))?,
            world_id: wire::WorldId::decode(&id(2))?,
            channel_id: wire::ChannelId::decode(&id(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: caps,
        })?,
    )
    .await?;
    let spatial =
        wire::world_spatial::encode_world_spatial(&wire::world_spatial::WorldSpatialObservation {
            content_generation: [17; 32],
            actor_position: wire::world_spatial::ActorPosition {
                x: 100,
                y: 0,
                floor: 0,
            },
        });
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[]).map_err(debug)?;
    let domains = [
        DomainSnapshot {
            domain_id: 1,
            revision: 1,
            snapshot_type: 1,
            payload: &spatial,
        },
        DomainSnapshot {
            domain_id: 2,
            revision: 1,
            snapshot_type: 1,
            payload: &overlay,
        },
    ];
    for frame in fixture::encode_single_chunk_snapshot(1, 1, 0, &domains)? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn reply(
    peer: &mut DuplexStream,
    id: u64,
    kind: u32,
    status: wire::CommandStatus,
    payload: &[u8],
) -> Result<Vec<u8>, Error> {
    let frame = read_frame(peer).await?;
    let sent = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!((sent.command_id, sent.command_type), (id, kind));
    write_frame(
        peer,
        &wire::encode_command_result(1, id, id, status, payload)?,
    )
    .await?;
    Ok(sent.payload.to_vec())
}

async fn bank_panel(link: &PlayLink) -> oteryn_client_ui::guild_bank::Panel {
    loop {
        let panel = link.guild_bank_panel();
        if !panel.pending {
            return panel;
        }
        tokio::task::yield_now().await;
    }
}

fn id(marker: u8) -> [u8; 16] {
    let mut bytes = [marker; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

fn uuid(value: &str) -> Result<[u8; 16], Error> {
    recorded(&value.replace('-', ""))?
        .try_into()
        .map_err(|_| "invalid UUID length".into())
}

fn recorded(value: &str) -> Result<Vec<u8>, Error> {
    (0..value.len())
        .step_by(2)
        .map(|offset| {
            Ok(u8::from_str_radix(
                value.get(offset..offset + 2).ok_or("invalid hex fixture")?,
                16,
            )?)
        })
        .collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn debug(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}
