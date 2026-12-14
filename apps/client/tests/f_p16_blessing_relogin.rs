//! Replay dispatch-recorded payloads through the client session and feature reducers.
use oteryn_client::play::{PlayLink, play_channel, run_session};
use oteryn_protocol_oteryn as wire;
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

const CAPS: &[u32] = &[3, 4, 6, 199, 382, 503, 584, 629];
const REGULAR: &str = "oteryn:blessing.the_spiritual_shielding";
const TWIST: &str = "oteryn:blessing.twist_of_fate";
const QUOTE_LINE: &str = "Do you want to buy Twist of Fate at the price for your current level?";
const PURCHASE_LINE: &str = "You have received the blessing.";

// Dispatch payloads recorded by the same-session P16 PostgreSQL case with
// OTERYN_F_P16_CAPTURE_DIR set. The peer below supplies fresh transport envelopes.
const STARTUP: &[u8] = &[
    10, 134, 1, 8, 1, 16, 1, 24, 2, 34, 126, 10, 32, 81, 34, 235, 183, 159, 116, 69, 205, 252, 240,
    171, 195, 212, 58, 162, 155, 239, 8, 251, 192, 11, 69, 70, 145, 107, 211, 163, 147, 141, 207,
    50, 191, 18, 4, 8, 4, 24, 14, 26, 16, 52, 58, 222, 2, 131, 91, 156, 99, 29, 63, 255, 194, 243,
    225, 37, 214, 34, 32, 8, 1, 18, 16, 52, 58, 222, 2, 131, 91, 156, 99, 29, 63, 255, 194, 243,
    225, 37, 214, 24, 1, 34, 4, 8, 4, 24, 14, 40, 3, 56, 100, 34, 32, 8, 5, 18, 16, 151, 173, 203,
    168, 172, 93, 131, 75, 36, 24, 97, 103, 235, 25, 168, 209, 24, 1, 34, 4, 8, 6, 24, 14, 40, 3,
    56, 100, 10, 99, 8, 2, 24, 1, 34, 93, 10, 91, 10, 32, 81, 34, 235, 183, 159, 116, 69, 205, 252,
    240, 171, 195, 212, 58, 162, 155, 239, 8, 251, 192, 11, 69, 70, 145, 107, 211, 163, 147, 141,
    207, 50, 191, 18, 22, 111, 116, 101, 114, 121, 110, 58, 99, 101, 108, 108, 47, 101, 110, 116,
    114, 121, 45, 100, 111, 111, 114, 26, 29, 111, 116, 101, 114, 121, 110, 58, 114, 101, 102, 101,
    114, 101, 110, 99, 101, 46, 115, 116, 97, 116, 101, 46, 99, 108, 111, 115, 101, 100, 32, 0, 10,
    28, 8, 9, 16, 1, 24, 1, 34, 20, 10, 8, 8, 1, 16, 239, 128, 1, 24, 1, 18, 8, 8, 2, 16, 213, 139,
    1, 24, 5, 10, 8, 8, 11, 16, 1, 24, 1, 34, 0, 10, 8, 8, 7, 16, 1, 24, 1, 34, 0, 10, 8, 8, 8, 16,
    1, 24, 1, 34, 0,
];
const RELOGIN: &[u8] = &[
    10, 134, 1, 8, 1, 16, 1, 24, 2, 34, 126, 10, 32, 81, 34, 235, 183, 159, 116, 69, 205, 252, 240,
    171, 195, 212, 58, 162, 155, 239, 8, 251, 192, 11, 69, 70, 145, 107, 211, 163, 147, 141, 207,
    50, 191, 18, 4, 8, 4, 24, 14, 26, 16, 52, 58, 222, 2, 131, 91, 156, 99, 29, 63, 255, 194, 243,
    225, 37, 214, 34, 32, 8, 1, 18, 16, 52, 58, 222, 2, 131, 91, 156, 99, 29, 63, 255, 194, 243,
    225, 37, 214, 24, 1, 34, 4, 8, 4, 24, 14, 40, 3, 56, 100, 34, 32, 8, 5, 18, 16, 151, 173, 203,
    168, 172, 93, 131, 75, 36, 24, 97, 103, 235, 25, 168, 209, 24, 1, 34, 4, 8, 6, 24, 14, 40, 3,
    56, 100, 10, 99, 8, 2, 24, 1, 34, 93, 10, 91, 10, 32, 81, 34, 235, 183, 159, 116, 69, 205, 252,
    240, 171, 195, 212, 58, 162, 155, 239, 8, 251, 192, 11, 69, 70, 145, 107, 211, 163, 147, 141,
    207, 50, 191, 18, 22, 111, 116, 101, 114, 121, 110, 58, 99, 101, 108, 108, 47, 101, 110, 116,
    114, 121, 45, 100, 111, 111, 114, 26, 29, 111, 116, 101, 114, 121, 110, 58, 114, 101, 102, 101,
    114, 101, 110, 99, 101, 46, 115, 116, 97, 116, 101, 46, 99, 108, 111, 115, 101, 100, 32, 0, 10,
    38, 8, 9, 16, 7, 24, 1, 34, 30, 10, 8, 8, 16, 16, 239, 128, 1, 24, 1, 18, 8, 8, 17, 16, 154,
    139, 1, 24, 40, 18, 8, 8, 18, 16, 213, 139, 1, 24, 4, 10, 8, 8, 11, 16, 6, 24, 1, 34, 0, 10, 8,
    8, 7, 16, 9, 24, 1, 34, 0, 10, 8, 8, 8, 16, 6, 24, 1, 34, 0,
];
const GREETING: &[u8] = &[
    10, 20, 10, 16, 151, 173, 203, 168, 172, 93, 131, 75, 36, 24, 97, 103, 235, 25, 168, 209, 16,
    1, 16, 1, 26, 135, 1, 87, 101, 108, 99, 111, 109, 101, 44, 32, 121, 111, 117, 110, 103, 32, 82,
    111, 116, 116, 101, 110, 32, 66, 108, 111, 111, 100, 32, 72, 101, 114, 111, 33, 32, 73, 102,
    32, 121, 111, 117, 32, 97, 114, 101, 32, 104, 101, 97, 118, 105, 108, 121, 32, 119, 111, 117,
    110, 100, 101, 100, 32, 111, 114, 32, 112, 111, 105, 115, 111, 110, 101, 100, 44, 32, 73, 32,
    99, 97, 110, 32, 123, 104, 101, 97, 108, 125, 32, 121, 111, 117, 32, 102, 111, 114, 32, 102,
    114, 101, 101, 32, 111, 114, 32, 121, 111, 117, 32, 119, 97, 110, 116, 32, 116, 104, 101, 32,
    123, 97, 100, 118, 101, 110, 116, 117, 114, 101, 114, 32, 115, 116, 111, 110, 101, 125, 63,
];
const QUOTE: &[u8] = &[
    10, 20, 10, 16, 151, 173, 203, 168, 172, 93, 131, 75, 36, 24, 97, 103, 235, 25, 168, 209, 16,
    1, 16, 1, 26, 69, 68, 111, 32, 121, 111, 117, 32, 119, 97, 110, 116, 32, 116, 111, 32, 98, 117,
    121, 32, 84, 119, 105, 115, 116, 32, 111, 102, 32, 70, 97, 116, 101, 32, 97, 116, 32, 116, 104,
    101, 32, 112, 114, 105, 99, 101, 32, 102, 111, 114, 32, 121, 111, 117, 114, 32, 99, 117, 114,
    114, 101, 110, 116, 32, 108, 101, 118, 101, 108, 63,
];
const PURCHASE: &[u8] = &[
    10, 20, 10, 16, 151, 173, 203, 168, 172, 93, 131, 75, 36, 24, 97, 103, 235, 25, 168, 209, 16,
    1, 16, 1, 26, 31, 89, 111, 117, 32, 104, 97, 118, 101, 32, 114, 101, 99, 101, 105, 118, 101,
    100, 32, 116, 104, 101, 32, 98, 108, 101, 115, 115, 105, 110, 103, 46,
];
const PURSE_AFTER: &[u8] = &[
    10, 8, 8, 1, 16, 239, 128, 1, 24, 1, 18, 8, 8, 3, 16, 154, 139, 1, 24, 40, 18, 8, 8, 2, 16,
    213, 139, 1, 24, 4,
];
const HOLDINGS_BEFORE_DEATH: &[u8] = &[
    8, 37, 111, 116, 101, 114, 121, 110, 58, 98, 108, 101, 115, 115, 105, 110, 103, 46, 98, 108,
    111, 111, 100, 95, 111, 102, 95, 116, 104, 101, 95, 109, 111, 117, 110, 116, 97, 105, 110, 37,
    111, 116, 101, 114, 121, 110, 58, 98, 108, 101, 115, 115, 105, 110, 103, 46, 104, 101, 97, 114,
    116, 95, 111, 102, 95, 116, 104, 101, 95, 109, 111, 117, 110, 116, 97, 105, 110, 36, 111, 116,
    101, 114, 121, 110, 58, 98, 108, 101, 115, 115, 105, 110, 103, 46, 116, 104, 101, 95, 101, 109,
    98, 114, 97, 99, 101, 95, 111, 102, 95, 116, 105, 98, 105, 97, 36, 111, 116, 101, 114, 121,
    110, 58, 98, 108, 101, 115, 115, 105, 110, 103, 46, 116, 104, 101, 95, 102, 105, 114, 101, 95,
    111, 102, 95, 116, 104, 101, 95, 115, 117, 110, 115, 40, 111, 116, 101, 114, 121, 110, 58, 98,
    108, 101, 115, 115, 105, 110, 103, 46, 116, 104, 101, 95, 115, 112, 97, 114, 107, 95, 111, 102,
    95, 116, 104, 101, 95, 112, 104, 111, 101, 110, 105, 120, 39, 111, 116, 101, 114, 121, 110, 58,
    98, 108, 101, 115, 115, 105, 110, 103, 46, 116, 104, 101, 95, 115, 112, 105, 114, 105, 116,
    117, 97, 108, 95, 115, 104, 105, 101, 108, 100, 105, 110, 103, 38, 111, 116, 101, 114, 121,
    110, 58, 98, 108, 101, 115, 115, 105, 110, 103, 46, 116, 104, 101, 95, 119, 105, 115, 100, 111,
    109, 95, 111, 102, 95, 115, 111, 108, 105, 116, 117, 100, 101, 29, 111, 116, 101, 114, 121,
    110, 58, 98, 108, 101, 115, 115, 105, 110, 103, 46, 116, 119, 105, 115, 116, 95, 111, 102, 95,
    102, 97, 116, 101, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0,
];
const HOLDINGS_AFTER_DEATH: &[u8] = &[
    8, 37, 111, 116, 101, 114, 121, 110, 58, 98, 108, 101, 115, 115, 105, 110, 103, 46, 98, 108,
    111, 111, 100, 95, 111, 102, 95, 116, 104, 101, 95, 109, 111, 117, 110, 116, 97, 105, 110, 37,
    111, 116, 101, 114, 121, 110, 58, 98, 108, 101, 115, 115, 105, 110, 103, 46, 104, 101, 97, 114,
    116, 95, 111, 102, 95, 116, 104, 101, 95, 109, 111, 117, 110, 116, 97, 105, 110, 36, 111, 116,
    101, 114, 121, 110, 58, 98, 108, 101, 115, 115, 105, 110, 103, 46, 116, 104, 101, 95, 101, 109,
    98, 114, 97, 99, 101, 95, 111, 102, 95, 116, 105, 98, 105, 97, 36, 111, 116, 101, 114, 121,
    110, 58, 98, 108, 101, 115, 115, 105, 110, 103, 46, 116, 104, 101, 95, 102, 105, 114, 101, 95,
    111, 102, 95, 116, 104, 101, 95, 115, 117, 110, 115, 40, 111, 116, 101, 114, 121, 110, 58, 98,
    108, 101, 115, 115, 105, 110, 103, 46, 116, 104, 101, 95, 115, 112, 97, 114, 107, 95, 111, 102,
    95, 116, 104, 101, 95, 112, 104, 111, 101, 110, 105, 120, 39, 111, 116, 101, 114, 121, 110, 58,
    98, 108, 101, 115, 115, 105, 110, 103, 46, 116, 104, 101, 95, 115, 112, 105, 114, 105, 116,
    117, 97, 108, 95, 115, 104, 105, 101, 108, 100, 105, 110, 103, 38, 111, 116, 101, 114, 121,
    110, 58, 98, 108, 101, 115, 115, 105, 110, 103, 46, 116, 104, 101, 95, 119, 105, 115, 100, 111,
    109, 95, 111, 102, 95, 115, 111, 108, 105, 116, 117, 100, 101, 29, 111, 116, 101, 114, 121,
    110, 58, 98, 108, 101, 115, 115, 105, 110, 103, 46, 116, 119, 105, 115, 116, 95, 111, 102, 95,
    102, 97, 116, 101, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0,
];
const PROTECTION_BEFORE_DEATH: &[u8] = &[
    134, 51, 131, 242, 129, 103, 92, 162, 1, 0, 0, 50, 0, 0, 0, 232, 3, 0, 0, 0, 0, 0, 0, 1, 17,
    232, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 232, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 8, 100,
    2, 39, 111, 116, 101, 114, 121, 110, 58, 98, 108, 101, 115, 115, 105, 110, 103, 46, 116, 104,
    101, 95, 115, 112, 105, 114, 105, 116, 117, 97, 108, 95, 115, 104, 105, 101, 108, 100, 105,
    110, 103, 29, 111, 116, 101, 114, 121, 110, 58, 98, 108, 101, 115, 115, 105, 110, 103, 46, 116,
    119, 105, 115, 116, 95, 111, 102, 95, 102, 97, 116, 101, 1, 255, 128, 103, 92, 162, 1, 0, 0, 1,
    1, 29, 111, 116, 101, 114, 121, 110, 58, 98, 108, 101, 115, 115, 105, 110, 103, 46, 116, 119,
    105, 115, 116, 95, 111, 102, 95, 102, 97, 116, 101,
];
const PROTECTION_AFTER_DEATH: &[u8] = &[
    134, 51, 131, 206, 130, 103, 92, 162, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 16, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 8, 100, 1, 39,
    111, 116, 101, 114, 121, 110, 58, 98, 108, 101, 115, 115, 105, 110, 103, 46, 116, 104, 101, 95,
    115, 112, 105, 114, 105, 116, 117, 97, 108, 95, 115, 104, 105, 101, 108, 100, 105, 110, 103, 2,
    57, 130, 103, 92, 162, 1, 0, 0, 0, 1, 29, 111, 116, 101, 114, 121, 110, 58, 98, 108, 101, 115,
    115, 105, 110, 103, 46, 116, 119, 105, 115, 116, 95, 111, 102, 95, 102, 97, 116, 101, 255, 128,
    103, 92, 162, 1, 0, 0, 1, 1, 29, 111, 116, 101, 114, 121, 110, 58, 98, 108, 101, 115, 115, 105,
    110, 103, 46, 116, 119, 105, 115, 116, 95, 111, 102, 95, 102, 97, 116, 101,
];

#[test]
fn paid_twist_dialogue_and_death_protection_reconcile_holdings_and_purse_after_relogin()
-> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    tokio::time::timeout(Duration::from_secs(20), scenario()).await?
                })
        })?
        .join()
        .map_err(|_| "blessing relogin scenario panicked")?
}

async fn scenario() -> TestResult {
    let npc = wire::npc_service::decode_npc_conversation(QUOTE)
        .map_err(debug)?
        .open
        .ok_or("captured quote focus")?
        .0;
    let (client, server) = tokio::io::duplex(1 << 20);
    let peer_task = tokio::spawn(peer(server, false));
    let (link, commands, outbox) = play_channel();
    let session = admit(client).await?;
    let task = tokio::spawn(run_session(session, commands, outbox));
    wait_for(|| link.inventory_panel().inventory.is_some()).await;
    let starting = link.inventory_panel().inventory.ok_or("login inventory")?;
    assert_eq!(starting.entries.len(), 1);
    let crystal_ref = starting.entries[0].item_definition_ref;
    assert_eq!(starting.entries[0].count.get(), 5);

    assert!(link.npc_dialogue_submit(npc, "hi"));
    let greeting = wire::npc_service::decode_npc_conversation(GREETING).map_err(debug)?;
    wait_for(|| link.npc_dialogue_panel().lines == greeting.lines).await;
    assert!(link.npc_dialogue_is_visible());
    assert!(link.npc_dialogue_submit(npc, "twist of fate"));
    wait_for(|| link.npc_dialogue_panel().lines == [QUOTE_LINE]).await;
    assert_eq!(link.inventory_panel().inventory, Some(starting));
    assert!(link.npc_dialogue_reply(npc, &[QUOTE_LINE.into()], "yes"));
    wait_for(|| link.npc_dialogue_panel().lines == [PURCHASE_LINE]).await;
    wait_for(|| {
        link.inventory_panel()
            .inventory
            .as_ref()
            .is_some_and(|inventory| inventory.entries.len() == 2)
    })
    .await;
    let paid = link.inventory_panel().inventory.ok_or("paid inventory")?;
    let crystals = paid
        .entries
        .iter()
        .find(|item| item.item_definition_ref == crystal_ref)
        .ok_or("remaining crystal coins")?;
    let platinum = paid
        .entries
        .iter()
        .find(|item| item.item_definition_ref != crystal_ref)
        .ok_or("platinum change")?;
    assert_eq!((crystals.count.get(), platinum.count.get()), (4, 40));
    check_holdings(&link, &[REGULAR, TWIST], true).await?;
    drop(link);
    task.await?;
    peer_task.await??;

    let (client, server) = tokio::io::duplex(1 << 20);
    let peer_task = tokio::spawn(peer(server, true));
    let (link, commands, outbox) = play_channel();
    let session = admit(client).await?;
    let task = tokio::spawn(run_session(session, commands, outbox));
    wait_for(|| link.inventory_panel().inventory.is_some()).await;
    assert!(!link.npc_dialogue_is_visible());
    let after = link
        .inventory_panel()
        .inventory
        .ok_or("relogin inventory")?;
    let counts = |inventory: &wire::item_view::CharacterInventory| {
        inventory
            .entries
            .iter()
            .map(|entry| (entry.item_definition_ref, entry.count))
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    assert_eq!(counts(&after), counts(&paid));
    check_holdings(&link, &[REGULAR], false).await?;
    let panel = link.blessings_panel();
    let details = panel.current_details().ok_or("relogin death protection")?;
    assert_eq!(details.history.len(), 2);
    assert!(!details.history[0].acquired);
    assert_eq!(details.history[0].blessings, [TWIST]);
    assert!(details.history[1].acquired);
    assert_eq!(details.history[1].blessings, [TWIST]);
    drop(link);
    task.await?;
    peer_task.await??;
    Ok(())
}

async fn check_holdings(link: &PlayLink, keys: &[&str], twist: bool) -> TestResult {
    link.blessings_request();
    wait_for(|| link.blessings_panel().current_details().is_some()).await;
    let panel = link.blessings_panel();
    assert_eq!(panel.holdings().ok_or("authoritative holdings")?, keys);
    assert_eq!(
        panel
            .current_details()
            .ok_or("death protection")?
            .forecast
            .twist,
        twist
    );
    Ok(())
}

async fn wait_for(mut condition: impl FnMut() -> bool) {
    while !condition() {
        tokio::task::yield_now().await;
    }
}

async fn admit(client: DuplexStream) -> TestResult<Session<DuplexStream>> {
    Ok(Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: wire::CharacterId::decode(&id(41))?,
            admission_material: b"p16-recorded-purchase",
            client_build_id: "p16-blessings-relogin",
            supported_capabilities: CAPS,
            deadline: Duration::from_secs(5),
        },
    )
    .await?)
}

async fn peer(mut peer: DuplexStream, relogin: bool) -> TestResult {
    use wire::{CommandStatus, npc_service};
    read_frame(&mut peer).await?;
    let session_id = if relogin { 51 } else { 50 };
    write_frame(
        &mut peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(session_id))?,
            world_id: wire::WorldId::decode(&id(42))?,
            channel_id: wire::ChannelId::decode(&id(43))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: CAPS,
        })?,
    )
    .await?;
    let domains = wire::decode_snapshot_body(if relogin { RELOGIN } else { STARTUP })?;
    let dialogue_revision = domains
        .iter()
        .find(|domain| domain.domain_id == 7)
        .ok_or("recorded NPC revision")?
        .revision;
    let inventory = domains
        .iter()
        .find(|domain| domain.domain_id == 9)
        .ok_or("recorded inventory domain")?;
    let inventory_revision = inventory.revision;
    for frame in wire::encode_single_chunk_snapshot(1, 1, 1, &domains)? {
        write_frame(&mut peer, &frame).await?;
    }
    let frame = read_frame(&mut peer).await?;
    let envelope = wire::decode_wire_envelope(&frame)?;
    let command = envelope.client_command(1)?;
    assert_eq!((command.command_id, command.command_type), (1, 664));
    assert!(command.payload.is_empty());
    write_frame(
        &mut peer,
        &wire::encode_command_result(1, 2, 1, CommandStatus::Accepted, &[0])?,
    )
    .await?;
    let mut sequence = 2;
    let mut command_id = 2;
    if !relogin {
        let npc = npc_service::decode_npc_conversation(QUOTE)
            .map_err(debug)?
            .open
            .ok_or("recorded NPC")?
            .0;
        for (offset, (text, dialogue)) in [
            ("hi", GREETING),
            ("twist of fate", QUOTE),
            ("yes", PURCHASE),
        ]
        .into_iter()
        .enumerate()
        {
            let frame = read_frame(&mut peer).await?;
            let envelope = wire::decode_wire_envelope(&frame)?;
            let command = envelope.client_command(1)?;
            assert_eq!((command.command_id, command.command_type), (command_id, 7));
            let intent = npc_service::decode_npc_talk_intent(command.payload).map_err(debug)?;
            assert_eq!((intent.npc_actor, intent.text.as_str()), (npc, text));
            sequence += 1;
            write_frame(
                &mut peer,
                &wire::encode_command_result(
                    1,
                    sequence,
                    command_id,
                    CommandStatus::Accepted,
                    &npc_service::encode_npc_intent_result(npc_service::NpcIntentDisposition::Ok),
                )?,
            )
            .await?;
            sequence += 1;
            let base = dialogue_revision + u64::try_from(offset)?;
            write_frame(
                &mut peer,
                &wire::encode_state_delta(1, sequence, 7, base, base + 1, 1, dialogue)?,
            )
            .await?;
            if text == "yes" {
                sequence += 1;
                write_frame(
                    &mut peer,
                    &wire::encode_state_delta(
                        1,
                        sequence,
                        9,
                        inventory_revision,
                        inventory_revision + 1,
                        1,
                        PURSE_AFTER,
                    )?,
                )
                .await?;
            }
            command_id += 1;
        }
    }
    let (holdings, protection) = if relogin {
        (HOLDINGS_AFTER_DEATH, PROTECTION_AFTER_DEATH)
    } else {
        (HOLDINGS_BEFORE_DEATH, PROTECTION_BEFORE_DEATH)
    };
    for (kind, request, reply) in [(6330, &[][..], holdings), (388, &[134][..], protection)] {
        let frame = read_frame(&mut peer).await?;
        let envelope = wire::decode_wire_envelope(&frame)?;
        let command = envelope.client_command(1)?;
        assert_eq!(
            (command.command_id, command.command_type, command.payload),
            (command_id, kind, request)
        );
        sequence += 1;
        write_frame(
            &mut peer,
            &wire::encode_command_result(1, sequence, command_id, CommandStatus::Accepted, reply)?,
        )
        .await?;
        command_id += 1;
    }
    let mut byte = [0];
    assert_eq!(
        tokio::io::AsyncReadExt::read(&mut peer, &mut byte).await?,
        0
    );
    Ok(())
}

fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

fn debug(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}
