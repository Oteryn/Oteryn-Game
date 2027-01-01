//! One frozen confirmation per server and globally unique character. Character
//! membership is account-owned; this stricter key permits at most one per account/character.
use crate::play::{Outbox, PlayLink, mailbox::lock};
use oteryn_client_runtime::{
    cui3::store as wire, server_mechanic::ServerMechanicCommand,
    server_modal::COMMAND_TYPE_HIRELING_STORE_SELECTION,
};
use sha2::{Digest, Sha256};
use std::{
    io::{self, Read},
    path::{Path, PathBuf},
};

#[derive(Debug, Clone)]
pub struct Record(PathBuf);

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Confirmation {
    kind: u32,
    bytes: Vec<u8>,
    digest: Vec<u8>,
}

fn is_purchase_confirmation(kind: u32) -> bool {
    matches!(
        kind,
        wire::COMMAND_TYPE_STORE_PURCHASE
            | wire::cosmetic_tokens::PURCHASE
            | COMMAND_TYPE_HIRELING_STORE_SELECTION
    )
}

impl Record {
    fn at(directory: &Path, server: &str, character: &str) -> Self {
        let mut hash = Sha256::new();
        hash.update(server.len().to_be_bytes());
        hash.update(server.as_bytes());
        hash.update(character.as_bytes());
        let key: String = hash
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Self(directory.join(format!("store-pending-{key}.json")))
    }

    fn load(&self) -> Option<Confirmation> {
        self.read().unwrap_or_else(|error| {
            eprintln!("Store: could not read the pending confirmation: {error}");
            None
        })
    }

    /// An error means the file could not be read, so it can still hold a sent purchase and is
    /// kept. Only readable contents that are no confirmation are discarded.
    fn read(&self) -> io::Result<Option<Confirmation>> {
        let mut bytes = Vec::new();
        match std::fs::File::open(&self.0) {
            Ok(file) => file.take(32_769).read_to_end(&mut bytes)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let decode = || -> io::Result<Confirmation> {
            if bytes.len() > 32_768 {
                return Err(io::Error::other("oversized confirmation"));
            }
            let record: Confirmation = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
            if !is_purchase_confirmation(record.kind)
                || wire::decode_purchase_request_with_hireling(&record.bytes).is_err()
                || record.digest != Sha256::digest(&record.bytes).as_slice()
            {
                return Err(io::Error::other("invalid confirmation"));
            }
            Ok(record)
        };
        Ok(decode()
            .inspect_err(|error| {
                eprintln!("Store: discarding invalid pending confirmation: {error}");
                let _ = std::fs::remove_file(&self.0);
            })
            .ok())
    }

    fn save(&self, command: &ServerMechanicCommand) -> io::Result<()> {
        let parent = self
            .0
            .parent()
            .ok_or_else(|| io::Error::other("confirmation directory"))?;
        std::fs::create_dir_all(parent)?;
        let guard = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.0.with_extension("lock"))?;
        guard.lock()?;
        if let Some(original) = self.read()? {
            return if original.kind == command.command_type && original.bytes == command.payload {
                Ok(())
            } else {
                Err(io::Error::other(
                    "retry the original pending purchase first",
                ))
            };
        }
        wire::decode_purchase_request_with_hireling(&command.payload)
            .map_err(|_| io::Error::other("invalid Store confirmation"))?;
        let record = Confirmation {
            kind: command.command_type,
            bytes: command.payload.clone(),
            digest: Sha256::digest(&command.payload).to_vec(),
        };
        let bytes = serde_json::to_vec(&record).map_err(io::Error::other)?;
        crate::atomic_file::publish_durable(&self.0, &bytes)
    }

    pub(crate) fn clear_completed(&self, expected: &[u8]) {
        let clear = || -> io::Result<()> {
            let guard = std::fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(self.0.with_extension("lock"))?;
            guard.lock()?;
            if self.load().is_some_and(|record| record.bytes == expected) {
                std::fs::remove_file(&self.0)?;
            }
            Ok(())
        };
        if let Err(error) = clear() {
            eprintln!("Store: could not clear completed confirmation: {error}");
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn clear(&self) {
        if let Err(error) = std::fs::remove_file(&self.0)
            && error.kind() != io::ErrorKind::NotFound
        {
            eprintln!("Store: could not clear completed confirmation: {error}");
        }
    }
}

impl PlayLink {
    pub(crate) fn configure_store_receipt(
        &self,
        config: Option<&crate::NativeLoginConfig>,
        character: &str,
    ) {
        let Some(config) = config else {
            return;
        };
        lock(&self.mailbox).connection.store_receipt_required = true;
        let Some(directory) = config
            .preference_path
            .as_deref()
            .and_then(Path::parent)
            .map(Path::to_owned)
            .or_else(crate::support_delivery::directory)
        else {
            return;
        };
        let record = Record::at(&directory, &config.gateway_url, character);
        let mut mailbox = lock(&self.mailbox);
        mailbox.connection.store_receipt = Some(record);
        mailbox.restore_store_confirmation();
        if mailbox.store.confirmed_purchase.is_some() {
            mailbox.store.feedback = Some(
                "A Store purchase needs reconciliation. Open the Store and use Retry purchase."
                    .into(),
            );
        }
    }
}

impl crate::play::mailbox::Mailbox {
    pub(in crate::play) fn restore_store_confirmation(&mut self) {
        if let Some(restored) = self
            .connection
            .store_receipt
            .as_ref()
            .and_then(Record::load)
        {
            self.connection.recovering_hireling_purchase =
                restored.kind == COMMAND_TYPE_HIRELING_STORE_SELECTION;
            // Keep the exact original bytes; no quote or offer is reconstructed.
            self.store.confirmed_purchase = Some(restored.bytes);
            self.store.purchase_unsent = false;
        }
    }

    /// Releases a new purchase that was not retained, and so was never sent. A purchase sent
    /// before stays locked: only its exact retry can settle it.
    fn release_unsent_purchase(&mut self) {
        self.store.pending = false;
        if std::mem::take(&mut self.store.purchase_unsent) {
            self.store.confirmed_purchase = None;
            self.restore_store_confirmation();
        }
    }
}

impl Outbox {
    pub(in crate::play) fn retain_store_confirmation(
        &self,
        command: &ServerMechanicCommand,
    ) -> bool {
        if !is_purchase_confirmation(command.command_type) {
            return true;
        }
        let mut mailbox = lock(&self.0);
        let Some(record) = &mailbox.connection.store_receipt else {
            if !mailbox.connection.store_receipt_required {
                mailbox.store.purchase_unsent = false;
                return true;
            }
            mailbox.release_unsent_purchase();
            mailbox.store.feedback = Some(
                "Could not retain the Store confirmation. Check local storage before purchasing."
                    .into(),
            );
            return false;
        };
        if let Err(error) = record.save(command) {
            mailbox.release_unsent_purchase();
            mailbox.store.feedback =
                Some(format!("Could not retain the Store confirmation: {error}"));
            return false;
        }
        mailbox.store.purchase_unsent = false;
        true
    }
}

#[cfg(any(test, feature = "test-support"))]
mod tests {
    use super::*;

    #[test]
    fn store_restore_conflict_releases_confirmation_on_fresh_entry()
    -> Result<(), Box<dyn std::error::Error>> {
        assert_refusal_releases_confirmation(false)
    }

    #[test]
    fn hireling_selector_refusal_releases_confirmation_on_fresh_entry()
    -> Result<(), Box<dyn std::error::Error>> {
        assert_refusal_releases_confirmation(true)
    }

    fn assert_refusal_releases_confirmation(modal: bool) -> Result<(), Box<dyn std::error::Error>> {
        use oteryn_client_runtime::server_mechanic::{CommandStatus, ServerMechanicResponse};

        let directory = tempfile::tempdir()?;
        let mut config = crate::NativeLoginConfig::from_env(|name| match name {
            "OTERYN_PLATFORM_URL" | "OTERYN_GATEWAY_URL" | "OTERYN_OAUTH_CLIENT_ID" => {
                Some("invalid".into())
            }
            _ => None,
        })?
        .ok_or("native config")?;
        config.preference_path = Some(directory.path().join("preferences.json"));

        let (link, _commands, outbox) = crate::play::play_channel();
        link.configure_store_receipt(Some(&config), "character");
        let mut id = [1; 16];
        id[6] = 0x70;
        id[8] = 0x80;
        let payload = wire::encode_purchase_request(&wire::StorePurchaseRequest {
            purchase_request_id: id,
            offer_key: if modal {
                "store:hireling:25437"
            } else {
                "store:exercise-sword"
            }
            .into(),
            catalog_revision: "revision".into(),
            price: if modal { 120 } else { 25 },
            currency: "TIBIA_COIN".into(),
            requested_name: None,
        })
        .map_err(|error| format!("{error:?}"))?;
        let command = ServerMechanicCommand {
            capability: if modal {
                oteryn_client_runtime::server_modal::CAPABILITY_SERVER_MODAL_V1
            } else {
                wire::CAPABILITY_STORE_V1
            },
            command_type: if modal {
                COMMAND_TYPE_HIRELING_STORE_SELECTION
            } else {
                wire::COMMAND_TYPE_STORE_PURCHASE
            },
            payload,
        };
        assert!(outbox.retain_store_confirmation(&command));
        drop((link, outbox));

        let refusal = |code| {
            wire::encode_purchase_result_selected(
                true,
                &wire::StorePurchaseResult {
                    code,
                    order_id: None,
                    operation_id: None,
                },
            )
            .map_err(|error| format!("{error:?}"))
        };
        let mut cases = vec![
            (CommandStatus::Rejected, Vec::new(), false),
            (
                CommandStatus::Rejected,
                oteryn_session::COMMAND_BUSY_REFUSAL.to_vec(),
                false,
            ),
            (CommandStatus::DuplicateOutcomeExpired, Vec::new(), false),
            (
                CommandStatus::Rejected,
                refusal(wire::StorePurchaseCode::PaidAwaitingDelivery)?,
                false,
            ),
            (
                CommandStatus::Rejected,
                refusal(wire::StorePurchaseCode::OfferUnavailable)?,
                true,
            ),
        ];
        // A peer without 753 must ignore a typed refusal even if a server sends it.
        if modal {
            cases.insert(
                4,
                (
                    CommandStatus::Rejected,
                    refusal(wire::StorePurchaseCode::OfferUnavailable)?,
                    false,
                ),
            );
        }
        for (status, payload, terminal) in cases {
            let (reentered, _commands, events) = crate::play::play_channel();
            reentered.configure_store_receipt(Some(&config), "character");
            events.store_initialize(true, modal);
            let retry = {
                let mut mailbox = lock(&reentered.mailbox);
                mailbox.store.paid_awaiting_delivery_supported = !modal || terminal;
                mailbox.store.purchase_confirmed = true;
                oteryn_client_ui::store::purchase(&mut mailbox.store).ok_or("restored retry")?
            };
            assert_eq!(retry, command);
            assert!(events.retain_store_confirmation(&retry));
            events.store_result(&ServerMechanicResponse {
                command_id: 1,
                server_sequence: 1,
                status,
                payload,
            });
            assert!(!reentered.store_panel().pending);

            let (fresh, mut commands, events) = crate::play::play_channel();
            fresh.configure_store_receipt(Some(&config), "character");
            events.store_initialize(true, modal);
            assert_eq!(
                fresh.store_panel().confirmed_purchase.as_deref(),
                (!terminal).then_some(command.payload.as_slice()),
                "restored confirmation after {status:?}"
            );
            assert_eq!(
                reentered.store_panel().confirmed_purchase.is_none(),
                terminal,
                "live confirmation after {status:?}"
            );
            if terminal {
                lock(&fresh.mailbox).store.browser.page = Some(exercise_offer_page());
                assert!(fresh.store_select_product(0));
                let page = oteryn_client_ui::store::confirmation_quote(&fresh.store_panel())
                    .ok_or("new purchase quote")?;
                assert!(fresh.store_confirm_purchase(&page, "", "", ""));
                let crate::combat_input::PlayCommand::ServerMechanic(next) = commands.try_recv()?
                else {
                    return Err("new purchase command".into());
                };
                let quote = wire::decode_purchase_request(&next.payload)
                    .map_err(|error| format!("{error:?}"))?;
                assert_eq!(quote.offer_key, "store:exercise-axe");
                assert_ne!(quote.purchase_request_id, id);
                assert!(events.retain_store_confirmation(&next));
            }
        }
        Ok(())
    }

    fn exercise_offer_page() -> wire::browse::Page {
        wire::browse::Page {
            categories: Vec::new(),
            products: vec![wire::browse::Product {
                details: None,
                category: "items".into(),
                revision: "revision".into(),
                offer: wire::StoreOffer {
                    offer_key: "store:exercise-axe".into(),
                    title: "Exercise Axe".into(),
                    price: 25,
                    currency: "TIBIA_COIN".into(),
                },
                artwork: wire::browse::Artwork {
                    kind: 0,
                    looks: [0; 2],
                },
            }],
            next: String::new(),
            total: 100,
            transferable: 0,
            transferable_known: false,
        }
    }

    #[test]
    fn restored_hireling_cancel_requires_negotiated_no_purchase_proof()
    -> Result<(), Box<dyn std::error::Error>> {
        for (offer, name) in [
            ("store:hireling:25437", ""),
            ("store:hireling:25438", "Morgan"),
        ] {
            for (selected, select_button, attempted, release) in [
                (true, 3, false, true),
                (true, 1, false, false),
                (false, 1, false, false),
                (false, 3, false, false),
                (true, 3, true, false),
            ] {
                assert_restored_cancel(offer, name, selected, select_button, attempted, release)?;
            }
        }
        Ok(())
    }

    fn assert_restored_cancel(
        offer: &str,
        name: &str,
        selected: bool,
        select_button: u8,
        attempted: bool,
        release: bool,
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::combat_input::PlayCommand;
        use oteryn_client_runtime::server_mechanic::{CommandStatus, ServerMechanicResponse};
        use oteryn_client_runtime::server_modal::{Answer, Dialog, Reply};

        let directory = tempfile::tempdir()?;
        let record = Record::at(directory.path(), "server", "character");
        let quote = wire::StoreCataloguePage {
            catalog_revision: "revision".into(),
            offers: vec![wire::StoreOffer {
                offer_key: offer.into(),
                title: "Hireling service".into(),
                price: if name.is_empty() { 120 } else { 250 },
                currency: "TIBIA_COIN".into(),
            }],
            next_page_cursor: String::new(),
            total_coins: 1000,
            transferable_coins: 0,
        };
        let open = || {
            let (link, commands, events) = crate::play::play_channel();
            lock(&link.mailbox).connection.store_receipt = Some(record.clone());
            events.store_initialize(true, true);
            {
                let mut mailbox = lock(&link.mailbox);
                mailbox.store.catalogue = Some(quote.clone());
                mailbox.store.paid_awaiting_delivery_supported = selected;
            }
            (link, commands, events)
        };
        let selector = |select_button| -> Result<_, &'static str> {
            Ok(ServerMechanicResponse {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload: Reply::Dialog(Dialog {
                    id: 42,
                    title: "Choose a Hireling".into(),
                    message: "Select a hireling below".into(),
                    choices: vec![(1, "Alex".into())],
                    buttons: vec![(select_button, "Select".into()), (2, "Cancel".into())],
                    default_button: None,
                    cancel_button: Some(2),
                    image: None,
                })
                .encode()?,
            })
        };

        let (link, mut commands, events) = open();
        assert!(link.store_confirm_purchase(&quote, name, "", ""));
        let PlayCommand::ServerMechanic(original) = commands.try_recv()? else {
            return Err("expected the Hireling selector command".into());
        };
        assert_eq!(original.command_type, COMMAND_TYPE_HIRELING_STORE_SELECTION);
        assert!(events.retain_store_confirmation(&original));
        events.store_result(&selector(if selected { 3 } else { 1 })?);
        assert_eq!(link.store_panel().hireling_modal_id, Some(42));
        drop((link, events, commands));

        let (link, mut commands, events) = open();
        assert!(link.store_confirm_purchase(&quote, name, "", ""));
        let PlayCommand::ServerMechanic(retry) = commands.try_recv()? else {
            return Err("expected Retry purchase".into());
        };
        assert_eq!(retry, original);
        assert!(events.retain_store_confirmation(&retry));
        events.store_result(&selector(select_button)?);
        if attempted {
            lock(&link.mailbox).store_modal_select_attempted(Answer {
                dialog_id: 42,
                button_id: select_button,
                choice_id: Some(1),
            });
        }
        events.store_modal_answered(Answer {
            dialog_id: 42,
            button_id: 2,
            choice_id: None,
        });
        assert_eq!(link.store_panel().hireling_modal_id, None);
        let remaining = (!release).then_some(original.payload);
        assert_eq!(link.store_panel().confirmed_purchase, remaining);
        assert_eq!(record.load().map(|record| record.bytes), remaining);
        lock(&link.mailbox).store.browser.page = Some(exercise_offer_page());
        assert_eq!(link.store_select_product(0), release);
        Ok(())
    }

    #[test]
    fn fresh_entry_reuses_modal_hireling_sex_change_purchase_id()
    -> Result<(), Box<dyn std::error::Error>> {
        for modal_input in [false, true] {
            assert_modal_purchase_reuses_id(modal_input)?;
        }
        Ok(())
    }

    fn assert_modal_purchase_reuses_id(
        modal_input: bool,
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::combat_input::PlayCommand;
        use oteryn_client_runtime::server_mechanic::{CommandStatus, ServerMechanicResponse};
        use oteryn_client_runtime::server_modal::{
            Answer, Dialog, Reply, input::encode_dialog_with_input,
        };

        let directory = tempfile::tempdir()?;
        let mut config = crate::NativeLoginConfig::from_env(|name| match name {
            "OTERYN_PLATFORM_URL" | "OTERYN_GATEWAY_URL" | "OTERYN_OAUTH_CLIENT_ID" => {
                Some("invalid".into())
            }
            _ => None,
        })?
        .ok_or("native config")?;
        config.preference_path = Some(directory.path().join("preferences.json"));

        let quote = wire::StoreCataloguePage {
            catalog_revision: "revision".into(),
            offers: vec![wire::StoreOffer {
                offer_key: "store:hireling:25437".into(),
                title: "Change Hireling sex".into(),
                price: 120,
                currency: "TIBIA_COIN".into(),
            }],
            next_page_cursor: String::new(),
            total_coins: 1000,
            transferable_coins: 0,
        };
        let confirm = || -> Result<_, Box<dyn std::error::Error>> {
            let (link, mut commands, outbox) = crate::play::play_channel();
            link.configure_store_receipt(Some(&config), "character");
            outbox.store_initialize(true, true);
            outbox.initialize_modal_selection(true, true, modal_input);
            lock(&link.mailbox).store.catalogue = Some(quote.clone());
            assert!(link.store_confirm_purchase(&quote, "", "", ""));
            let PlayCommand::ServerMechanic(command) = commands.try_recv()? else {
                return Err("expected a Store purchase command".into());
            };
            assert_eq!(command.command_type, COMMAND_TYPE_HIRELING_STORE_SELECTION);
            assert!(outbox.retain_store_confirmation(&command));
            Ok((link, outbox, commands, command))
        };
        let purchase_id = |command: &ServerMechanicCommand| {
            wire::decode_purchase_request_with_hireling(&command.payload)
                .map(|(request, _)| request.purchase_request_id)
                .map_err(|_| "invalid purchase")
        };
        let selection = Dialog {
            id: 42,
            title: "Choose a Hireling".into(),
            message: "Select a hireling below".into(),
            choices: vec![(1, "Alex".into())],
            buttons: vec![(1, "Select".into()), (2, "Cancel".into())],
            default_button: Some(1),
            cancel_button: Some(2),
            image: None,
        };
        let answer = Answer {
            dialog_id: selection.id,
            button_id: 1,
            choice_id: Some(1),
        };
        let reply = ServerMechanicResponse {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: if modal_input {
                encode_dialog_with_input(&selection, None)?
            } else {
                Reply::Dialog(selection).encode()?
            },
        };

        let (link, outbox, _, original) = confirm()?;
        outbox.store_result(&reply);
        // Simulate exiting before the client can apply an answer acknowledgement.
        drop((link, outbox));

        let (reentered, outbox, mut commands, retry) = confirm()?;
        assert_eq!(purchase_id(&retry)?, purchase_id(&original)?);
        assert_eq!(retry, original);

        outbox.store_result(&reply);
        assert_eq!(
            lock(&reentered.mailbox).store.hireling_modal_id,
            Some(answer.dialog_id)
        );
        outbox.store_modal_answered(Answer {
            dialog_id: answer.dialog_id + 1,
            ..answer
        });
        let (_, _, _, still_pending) = confirm()?;
        assert_eq!(still_pending, original);

        outbox.store_modal_answered(Answer {
            button_id: 2,
            choice_id: None,
            ..answer
        });
        assert_eq!(reentered.store_panel().hireling_modal_id, None);
        assert_eq!(
            reentered.store_panel().confirmed_purchase.as_deref(),
            Some(original.payload.as_slice())
        );
        let (_, _, _, restored_after_cancel) = confirm()?;
        assert_eq!(restored_after_cancel, original);

        assert!(reentered.store_confirm_purchase(&quote, "", "", ""));
        let PlayCommand::ServerMechanic(after_cancel) = commands.try_recv()? else {
            return Err("expected Retry purchase after Cancel".into());
        };
        assert_eq!(after_cancel, original);
        assert!(outbox.retain_store_confirmation(&after_cancel));
        outbox.store_result(&reply);
        outbox.store_modal_answered(answer);
        assert!(reentered.store_panel().confirmed_purchase.is_none());
        let (_, _, _, next) = confirm()?;
        assert_ne!(purchase_id(&next)?, purchase_id(&original)?);
        Ok(())
    }

    #[test]
    fn hunting_checkout_replays_exact_confirmation_after_restart()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let record = Record::at(directory.path(), "server", "character");
        let mut id = [1; 16];
        id[6] = 0x70;
        id[8] = 0x80;
        let original = ServerMechanicCommand {
            capability: wire::CAPABILITY_STORE_V1,
            command_type: wire::COMMAND_TYPE_STORE_PURCHASE,
            payload: wire::encode_purchase_request(&wire::StorePurchaseRequest {
                purchase_request_id: id,
                offer_key: "store:xp-boost-1".into(),
                catalog_revision: "store-r1".into(),
                price: 30,
                currency: "TIBIA_COIN".into(),
                requested_name: None,
            })
            .map_err(|error| io::Error::other(format!("{error:?}")))?,
        };

        let (link, _, outbox) = crate::play::play_channel();
        lock(&link.mailbox).connection.store_receipt = Some(record.clone());
        assert!(outbox.retain_store_confirmation(&original));
        drop((link, outbox));

        let (restarted, _, outbox) = crate::play::play_channel();
        lock(&restarted.mailbox).connection.store_receipt = Some(record.clone());
        outbox.store_initialize(true, false);
        let retry = {
            let mut mailbox = lock(&restarted.mailbox);
            mailbox.store.purchase_confirmed = true;
            oteryn_client_ui::store::purchase(&mut mailbox.store)
                .ok_or("restored hunting checkout")?
        };
        assert_eq!(retry, original);
        assert!(outbox.retain_store_confirmation(&retry));
        record.clear_completed(&retry.payload);
        assert!(record.load().is_none());
        Ok(())
    }

    #[test]
    fn fresh_entry_restores_exact_confirmation_and_corrupt_record_is_discarded()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory =
            std::env::temp_dir().join(format!("store-confirmation-{}", std::process::id()));
        std::fs::create_dir_all(&directory)?;
        let record = Record::at(&directory, "server", "character");
        record.clear();
        let mut id = [1; 16];
        id[6] = 0x70;
        id[8] = 0x80;
        let bytes = wire::encode_purchase_request(&wire::StorePurchaseRequest {
            purchase_request_id: id,
            offer_key: "store:exercise-sword".into(),
            catalog_revision: "revision".into(),
            price: 25,
            currency: "TIBIA_COIN".into(),
            requested_name: None,
        })
        .map_err(|error| io::Error::other(format!("{error:?}")))?;
        let command = ServerMechanicCommand {
            capability: wire::CAPABILITY_STORE_V1,
            command_type: wire::COMMAND_TYPE_STORE_PURCHASE,
            payload: bytes.clone(),
        };
        let (link, _commands, outbox) = crate::play::play_channel();
        lock(&link.mailbox).connection.store_receipt = Some(record.clone());
        assert!(outbox.retain_store_confirmation(&command));
        drop((link, outbox));
        let mut config = crate::NativeLoginConfig::from_env(|name| match name {
            "OTERYN_PLATFORM_URL" | "OTERYN_GATEWAY_URL" | "OTERYN_OAUTH_CLIENT_ID" => {
                Some("invalid".into())
            }
            _ => None,
        })?
        .ok_or("native config")?;
        config.gateway_url = "server".into();
        config.preference_path = Some(directory.join("preferences.json"));
        let (reentered, _commands, events) = crate::play::play_channel();
        reentered.configure_store_receipt(Some(&config), "character");
        events.store_initialize(true, false);
        let retried = {
            let mut mailbox = lock(&reentered.mailbox);
            mailbox.store.purchase_confirmed = true;
            oteryn_client_ui::store::purchase(&mut mailbox.store).ok_or("restored retry")?
        };
        assert_eq!(retried, command);
        assert!(events.retain_store_confirmation(&retried));
        let fresh = Record::at(&directory, "server", "character");
        assert_eq!(fresh.load().ok_or("confirmation")?.bytes, bytes);
        let mut different = command.clone();
        different.payload.push(0);
        assert!(fresh.save(&different).is_err());
        std::fs::write(&fresh.0, b"corrupt")?;
        assert!(fresh.load().is_none());
        assert!(!fresh.0.exists());
        let (after_corruption, _commands, after_events) = crate::play::play_channel();
        after_corruption.configure_store_receipt(Some(&config), "character");
        after_events.store_initialize(true, false);
        assert!(
            lock(&after_corruption.mailbox)
                .store
                .confirmed_purchase
                .is_none()
        );
        std::fs::remove_dir_all(directory)?;
        Ok(())
    }

    fn receipt_config(
        directory: &Path,
    ) -> Result<crate::NativeLoginConfig, Box<dyn std::error::Error>> {
        let mut config = crate::NativeLoginConfig::from_env(|name| match name {
            "OTERYN_PLATFORM_URL" | "OTERYN_GATEWAY_URL" | "OTERYN_OAUTH_CLIENT_ID" => {
                Some("invalid".into())
            }
            _ => None,
        })?
        .ok_or("native config")?;
        config.preference_path = Some(directory.join("preferences.json"));
        Ok(config)
    }

    type Client = (
        PlayLink,
        tokio::sync::mpsc::UnboundedReceiver<crate::combat_input::PlayCommand>,
        Outbox,
    );

    fn receipt_client(config: &crate::NativeLoginConfig) -> Client {
        let (link, commands, outbox) = crate::play::play_channel();
        link.configure_store_receipt(Some(config), "character");
        outbox.store_initialize(true, false);
        lock(&link.mailbox).store.browser.page = Some(exercise_offer_page());
        (link, commands, outbox)
    }

    fn confirm_axe(
        (link, commands, _): &mut Client,
    ) -> Result<ServerMechanicCommand, Box<dyn std::error::Error>> {
        assert!(link.store_select_product(0));
        let quote = oteryn_client_ui::store::confirmation_quote(&link.store_panel())
            .ok_or("purchase quote")?;
        assert!(link.store_confirm_purchase(&quote, "", "", ""));
        match commands.try_recv()? {
            crate::combat_input::PlayCommand::ServerMechanic(command) => Ok(command),
            other => Err(format!("purchase command, got {other:?}").into()),
        }
    }

    /// Nothing reached the server, so the Store must not stay locked on that purchase.
    #[test]
    fn crv10_unsent_purchase_is_released_when_it_cannot_be_retained()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let storage = directory.path().join("storage");
        std::fs::write(&storage, b"a file where the directory belongs")?;
        let config = receipt_config(&storage)?;
        let mut client = receipt_client(&config);
        let refused = confirm_axe(&mut client)?;
        assert!(!client.2.retain_store_confirmation(&refused));
        let panel = client.0.store_panel();
        assert!(!panel.pending);
        assert!(panel.confirmed_purchase.is_none());
        assert!(
            panel
                .feedback
                .is_some_and(|text| text.starts_with("Could not retain the Store confirmation"))
        );

        std::fs::remove_file(&storage)?;
        let retained = confirm_axe(&mut client)?;
        assert!(client.2.retain_store_confirmation(&retained));
        assert_eq!(
            client.0.store_panel().confirmed_purchase,
            Some(retained.payload)
        );
        Ok(())
    }

    /// A purchase that may have reached the server keeps its lock when a retry cannot be retained.
    #[test]
    fn crv10_sent_purchase_stays_locked_when_its_retry_cannot_be_retained()
    -> Result<(), Box<dyn std::error::Error>> {
        use oteryn_client_runtime::server_mechanic::{CommandStatus, ServerMechanicResponse};
        let directory = tempfile::tempdir()?;
        let storage = directory.path().join("storage");
        let config = receipt_config(&storage)?;
        let mut client = receipt_client(&config);
        let sent = confirm_axe(&mut client)?;
        assert!(client.2.retain_store_confirmation(&sent));
        client.2.store_result(&ServerMechanicResponse {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Rejected,
            payload: Vec::new(),
        });
        std::fs::remove_dir_all(&storage)?;
        std::fs::write(&storage, b"a file where the directory belongs")?;
        let retry = {
            let mut mailbox = lock(&client.0.mailbox);
            mailbox.store.purchase_confirmed = true;
            oteryn_client_ui::store::purchase(&mut mailbox.store).ok_or("retry")?
        };
        assert_eq!(retry, sent);
        assert!(!client.2.retain_store_confirmation(&retry));
        assert_eq!(
            client.0.store_panel().confirmed_purchase,
            Some(sent.payload)
        );
        Ok(())
    }

    /// Only a record that was read and found invalid may be discarded.
    #[cfg(unix)]
    #[test]
    fn crv10_transient_read_error_keeps_the_saved_confirmation()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let config = receipt_config(directory.path())?;
        let mut first = receipt_client(&config);
        let original = confirm_axe(&mut first)?;
        assert!(first.2.retain_store_confirmation(&original));
        drop(first);

        // A directory at the record path opens but cannot be read.
        let record = Record::at(directory.path(), &config.gateway_url, "character");
        let aside = directory.path().join("aside.json");
        let blocker = directory.path().join("blocker");
        std::fs::rename(&record.0, &aside)?;
        std::fs::create_dir(&blocker)?;
        std::os::unix::fs::symlink(&blocker, &record.0)?;
        let mut blocked = receipt_client(&config);
        assert!(
            std::fs::symlink_metadata(&record.0).is_ok(),
            "an unreadable record was deleted"
        );
        let second = confirm_axe(&mut blocked)?;
        assert_ne!(second.payload, original.payload);
        assert!(!blocked.2.retain_store_confirmation(&second));

        std::fs::remove_file(&record.0)?;
        std::fs::rename(&aside, &record.0)?;
        let fresh = receipt_client(&config);
        assert_eq!(
            fresh.0.store_panel().confirmed_purchase.as_ref(),
            Some(&original.payload)
        );
        // The running client meets the original on its next attempt and offers only that one.
        let third = confirm_axe(&mut blocked)?;
        assert!(!blocked.2.retain_store_confirmation(&third));
        assert_eq!(
            blocked.0.store_panel().confirmed_purchase,
            Some(original.payload)
        );
        Ok(())
    }
}
