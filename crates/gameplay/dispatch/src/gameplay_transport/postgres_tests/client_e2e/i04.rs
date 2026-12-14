use super::super::client_e2e_combat_wait as client_wait;
use super::super::fixture::{Harness, debug, id};
use super::TestResult;
use super::super::client_e2e_runtime::play;
use super::support::{self, Case, Client, item_ref, runtime};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_ui::item_inscription::{self as ui, Inscription, WriteCheck};
use oteryn_protocol_oteryn::mail::{self, MailIntent, MailOutcome};
use runtime::raw_feature::{CommandStatus, FeatureCommand, send};

const TEXT: &str = "One entry, sealed.";

#[test]
fn client_e2e_i04_write_once_displays_text_and_blocks_overwrite() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    support::scenario(Case::I04)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let source = "oteryn:item.tibia.i8747";
    let sealed = "oteryn:item.tibia.i8748";
    super::super::item_forge_fixtures::support::seed_items(h, &[(90, source, 1, 0)]).await?;
    let initial = item_ref(owner, source)?;
    let written = item_ref(owner, sealed)?;
    play(owner, admitted, async |mut client| {
        let mut panel = Inscription {
            selected: client.is_selected(ui::CAPABILITY_ITEM_INSCRIPTION_READ_V1),
            ..Default::default()
        };
        let handle = visible(&client, initial)?;
        let reply = read(&mut client, &mut panel, handle).await?;
        assert!(reply.writable);
        assert!(reply.text.is_empty());
        assert_eq!(ui::write_check(&panel, handle, TEXT), WriteCheck::Allowed);
        write(&mut client, handle, TEXT, MailOutcome::TextWritten).await?;

        client_wait::for_client_state(&mut client, "sealed inscription inventory", |client| {
            client.inventory().is_some_and(|inventory| {
                inventory.entries.iter().any(|entry| entry.item_definition_ref == written)
            })
        }).await?;
        let handle = visible(&client, written)?;
        // An already submitted edit can arrive after the preceding write sealed the item.
        write(&mut client, handle, "unwanted replacement", MailOutcome::NotWritable).await?;
        let reply = read(&mut client, &mut panel, handle).await?;
        assert_eq!(reply.text, TEXT);
        assert!(!reply.writable);
        assert!(matches!(ui::write_check(&panel, handle, "replacement"), WriteCheck::Refused(_)));
        let durable: (String, String, String) = sqlx::query_as("SELECT i.definition_production_key,t.text,t.text_revision::text FROM game_item_texts t JOIN game_item_instances i USING(item_instance_id) WHERE t.item_instance_id=encode($1,'hex')::uuid")
            .bind(id(90).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(durable, (sealed.into(), TEXT.into(), "1".into()));
        Ok(())
    }).await
}

fn visible(client: &Client, definition: std::num::NonZeroU32) -> TestResult<u64> {
    Ok(client
        .inventory()
        .ok_or("inventory")?
        .entries
        .iter()
        .find(|entry| entry.item_definition_ref == definition)
        .ok_or("visible inscription item")?
        .handle
        .get())
}

async fn read(client: &mut Client, panel: &mut Inscription, handle: u64) -> TestResult<ui::Reply> {
    let command = ui::request(panel, handle).ok_or("read inscription command")?;
    let reply = send(client, &command).await?;
    ui::apply_result(panel, &command, &reply).ok_or_else(|| "read inscription response".into())
}

async fn write(client: &mut Client, handle: u64, text: &str, outcome: MailOutcome) -> TestResult {
    let command = FeatureCommand {
        capability: u32::from(mail::CAPABILITY_MAIL_V1),
        kind: u32::from(mail::COMMAND_TYPE_MAIL),
        payload: mail::encode_intent(&MailIntent::WriteText {
            item_handle: handle,
            text: text.into(),
        })
        .map_err(debug)?,
    };
    let reply = send(client, &command).await?;
    assert_eq!(reply.status, CommandStatus::Accepted);
    assert_eq!(reply.payload, [outcome as u8]);
    Ok(())
}
