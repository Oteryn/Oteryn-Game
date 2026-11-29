//! Seeded rows use the disposable node's root-only control socket and then
//! re-admit to read the durable state through the ordinary player path.
use super::*;

pub(super) fn declare_seeded(row: &str, prerequisites: &str, reason: &str) {
    evidence(&format!(
        "row={row} mode=seeded prerequisites={prerequisites} reason={reason:?}"
    ));
}

pub(super) struct DedicatedCharacter {
    accounts: [String; 1],
    characters: [[u8; 16]; 1],
}

impl DedicatedCharacter {
    pub(super) fn clients<'a>(&'a self, scope: &SeamClients<'a>) -> SeamClients<'a> {
        SeamClients {
            accounts: &self.accounts,
            characters: &self.characters,
            ..*scope
        }
    }
}

pub(super) async fn dedicated_character(
    scope: &SeamClients<'_>,
    account_env: &str,
) -> TestResult<DedicatedCharacter> {
    let account = required(account_env)?;
    let account_id = crate::node::uuid_bytes(&account).ok_or("invalid preparation account")?;
    if scope
        .accounts
        .iter()
        .any(|existing| crate::node::uuid_bytes(existing) == Some(account_id))
    {
        return Err("preparation account overlaps a shared fixture".into());
    }
    let mut database = sqlx::PgConnection::connect(scope.url).await?;
    let rows: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT uuid_send(character_id) FROM game_character_roots
         WHERE account_id=$1::uuid AND world_id=encode($2,'hex')::uuid LIMIT 2",
    )
    .bind(&account)
    .bind(scope.world.as_slice())
    .fetch_all(&mut database)
    .await?;
    database.close().await?;
    let [row] = rows.as_slice() else {
        return Err("preparation account must have exactly one character in this world".into());
    };
    Ok(DedicatedCharacter {
        accounts: [account],
        characters: [row.as_slice().try_into()?],
    })
}

pub(super) async fn grant_premium(client: &oteryn_dev_client::DevClientSession) -> TestResult {
    request_fixture_control(
        uuid_text(client.join_snapshot().game_session_id.as_bytes()),
        "--profile",
        "premium".to_owned(),
    )
    .await?;
    Ok(())
}

async fn unequip_w01b_hands(client: &mut oteryn_dev_client::DevClientSession) -> TestResult {
    use oteryn_dev_client::{ItemMoveDestination, ItemMoveIntent, SessionEvent};
    use oteryn_protocol_oteryn::item_view::{EquipmentSlot, ItemMoveOutcome};

    for slot in [EquipmentSlot::RightHand, EquipmentSlot::LeftHand] {
        let inventory = client.inventory().ok_or("W01b starter inventory absent")?;
        let Some(item) = inventory.equipment.iter().find(|entry| entry.slot == slot) else {
            continue;
        };
        let source = item.item.handle;
        client.take_events();
        let reply = client
            .move_item(&ItemMoveIntent {
                source,
                destination: ItemMoveDestination::MainBackpack,
            })
            .await?;
        if reply.status != CommandStatus::Accepted || reply.outcome != ItemMoveOutcome::Moved {
            return Err(format!("W01b {slot:?} unequip refused: {reply:?}").into());
        }
        tokio::time::timeout(Duration::from_secs(6), async {
            loop {
                if client.take_events().into_iter().any(|event| {
                    matches!(event, SessionEvent::Inventory(delta)
                        if delta.server_sequence > reply.result_server_sequence
                            && delta.value.equipment.iter().all(|entry| entry.slot != slot)
                            && delta.value.entries.iter().any(|entry| entry.handle == source))
                }) {
                    return TestResult::Ok(());
                }
                client.service_liveness(Duration::from_millis(100)).await?;
            }
        })
        .await
        .map_err(|_| format!("W01b {slot:?} unequip inventory delta missing"))??;
    }
    Ok(())
}

pub(super) async fn w01b_rat_hunter(
    row: &str,
    clients: &SeamClients<'_>,
    tag: u8,
) -> TestResult<oteryn_dev_client::DevClientSession> {
    use oteryn_protocol_oteryn::{
        attack::{AttackIntentDisposition, ChaseMode, FightModes},
        cyclopedia_character,
    };

    const LEVEL: u32 = 50;
    const VOCATION: &str = "sorcerer";
    declare_seeded(
        row,
        "sorcerer-level-50",
        "unarmed combat that clears Rat mitigation without skipping the damage delta",
    );
    let mut staging = connect_character(clients, tag, 0).await?;
    let session = staging.join_snapshot().game_session_id;
    request_fixture_control(
        uuid_text(session.as_bytes()),
        "--profile",
        "w01b-rat".to_owned(),
    )
    .await?;
    evidence(&format!(
        "FIXTURE row={row} profile=w01b-rat vocation=sorcerer level=50 session={}",
        uuid_text(session.as_bytes())
    ));
    full_row_w01b::logout(&mut staging, clients).await?;
    drop(staging);

    let mut client = connect_character(clients, tag, 0).await?;
    if client.join_snapshot().game_session_id == session {
        return Err("W01b seed reused the staging session".into());
    }
    let stats = client
        .session_mut()
        .gated_command(
            cyclopedia_character::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
            cyclopedia_character::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
            &[1, 0, 0, 1],
        )
        .await?;
    if stats.status != CommandStatus::Accepted {
        return Err(format!("W01b seeded GeneralStats refused: {stats:?}").into());
    }
    let vocation_selected = general_stats::selected(&client);
    let vocation = general_stats::validate(&stats.payload, vocation_selected)?;
    let level = u32::from_le_bytes(stats.payload[9..13].try_into()?);
    if level != LEVEL
        || (vocation_selected && vocation != cyclopedia_character::vocation_id(VOCATION))
    {
        return Err(format!(
            "W01b seeded GeneralStats mismatch: level={level} vocation={vocation:?}"
        )
        .into());
    }
    unequip_w01b_hands(&mut client).await?;
    // Crystal's Rat flees at low health. Set ordinary chase before the first attack.
    let modes = FightModes {
        chase: ChaseMode::Chase,
        ..FightModes::DEFAULT
    };
    client.take_events();
    let reply = client.session_mut().set_fight_modes(&modes).await?;
    if reply.status != CommandStatus::Accepted || reply.disposition != AttackIntentDisposition::Ok {
        return Err(format!("W01b chase mode refused: {reply:?}").into());
    }
    // The command result precedes its domain-10 state delta on the wire.
    tokio::time::timeout(Duration::from_secs(6), async {
        loop {
            for event in client.take_events() {
                if let oteryn_dev_client::SessionEvent::ActorCombatState(delta) = event
                    && delta.server_sequence > reply.result_server_sequence
                {
                    if delta.value.modes != modes {
                        return Err(
                            format!("W01b chase mode delta mismatch: {:?}", delta.value).into()
                        );
                    }
                    return TestResult::Ok(());
                }
            }
            client.service_liveness(Duration::from_millis(100)).await?;
        }
    })
    .await
    .map_err(|_| "W01b chase mode state delta missing")??;
    evidence(&format!(
        "W01B_SEEDED row={row} level={level} hands=empty chase=on"
    ));
    Ok(client)
}
