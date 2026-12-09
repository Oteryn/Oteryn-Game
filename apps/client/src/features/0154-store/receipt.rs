//! One frozen confirmation per server and globally unique character. Character
//! membership is account-owned; this stricter key permits at most one per account/character.
use crate::play::{Outbox, PlayLink, mailbox::lock};
use oteryn_client_runtime::{cui3::store as wire, server_mechanic::ServerMechanicCommand};
use sha2::{Digest, Sha256};
use std::{
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

#[derive(Debug, Clone)]
pub(crate) struct Record(PathBuf);

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Confirmation {
    kind: u32,
    bytes: Vec<u8>,
    digest: Vec<u8>,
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
        let read = || -> io::Result<Confirmation> {
            let mut bytes = Vec::new();
            std::fs::File::open(&self.0)?
                .take(32_769)
                .read_to_end(&mut bytes)?;
            if bytes.len() > 32_768 {
                return Err(io::Error::other("oversized confirmation"));
            }
            let record: Confirmation = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
            if !matches!(
                record.kind,
                wire::COMMAND_TYPE_STORE_PURCHASE | wire::cosmetic_tokens::PURCHASE
            ) || wire::decode_purchase_request_with_hireling(&record.bytes).is_err()
                || record.digest != Sha256::digest(&record.bytes).as_slice()
            {
                return Err(io::Error::other("invalid confirmation"));
            }
            Ok(record)
        };
        match read() {
            Ok(record) => Some(record),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => {
                eprintln!("Store: discarding unreadable pending confirmation: {error}");
                let _ = std::fs::remove_file(&self.0);
                None
            }
        }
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
        if let Some(original) = self.load() {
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
        let temporary = self.0.with_extension("tmp");
        let mut file = std::fs::File::create(&temporary)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        std::fs::rename(temporary, &self.0)
    }

    pub(crate) fn confirmation(&self) -> Option<Vec<u8>> {
        self.load().map(|record| record.bytes)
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

    #[cfg(test)]
    pub(crate) fn clear(&self) {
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
        let restored = record.load();
        let mut mailbox = lock(&self.mailbox);
        mailbox.connection.store_receipt = Some(record);
        if let Some(restored) = restored {
            // Keep the exact original bytes; no quote or offer is reconstructed.
            mailbox.store.confirmed_purchase = Some(restored.bytes);
            mailbox.store.feedback = Some(
                "A Store purchase needs reconciliation. Open the Store and use Retry purchase."
                    .into(),
            );
        }
    }
}

impl Outbox {
    pub(in crate::play) fn retain_store_confirmation(
        &self,
        command: &ServerMechanicCommand,
    ) -> bool {
        if !matches!(
            command.command_type,
            wire::COMMAND_TYPE_STORE_PURCHASE | wire::cosmetic_tokens::PURCHASE
        ) {
            return true;
        }
        let mut mailbox = lock(&self.0);
        let Some(record) = &mailbox.connection.store_receipt else {
            if !mailbox.connection.store_receipt_required {
                return true;
            }
            mailbox.store.pending = false;
            mailbox.store.feedback = Some(
                "Could not retain the Store confirmation. Check local storage before purchasing."
                    .into(),
            );
            return false;
        };
        if let Err(error) = record.save(command) {
            mailbox.store.pending = false;
            mailbox.store.feedback =
                Some(format!("Could not retain the Store confirmation: {error}"));
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_restore_conflict_releases_confirmation_on_fresh_entry()
    -> Result<(), Box<dyn std::error::Error>> {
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
            offer_key: "store:exercise-sword".into(),
            catalog_revision: "revision".into(),
            price: 25,
            currency: "TIBIA_COIN".into(),
            requested_name: None,
        })
        .map_err(|error| format!("{error:?}"))?;
        let command = ServerMechanicCommand {
            capability: wire::CAPABILITY_STORE_V1,
            command_type: wire::COMMAND_TYPE_STORE_PURCHASE,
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
        for (status, payload, terminal) in [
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
        ] {
            let (reentered, _commands, events) = crate::play::play_channel();
            reentered.configure_store_receipt(Some(&config), "character");
            events.store_initialize(true, false);
            let retry = {
                let mut mailbox = lock(&reentered.mailbox);
                mailbox.store.paid_awaiting_delivery_supported = true;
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
            events.store_initialize(true, false);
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
                lock(&fresh.mailbox).store.browser.page = Some(wire::browse::Page {
                    categories: Vec::new(),
                    products: vec![wire::browse::Product {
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
                });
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
}
