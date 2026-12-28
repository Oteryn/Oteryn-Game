use super::*;
use oteryn_platform_client::native_login::{AccessToken, NativeTicket, OwnerCharacter};
use serde::{Deserialize, Serialize};

pub(super) const RECOVERY_REVOCATION_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LastCharacter {
    character: String,
    /// Absent in a file written before quick login restored the World.
    #[serde(default)]
    world: Option<String>,
    channel: Option<String>,
}
fn last_character(folder: &std::path::Path) -> Option<LastCharacter> {
    let bytes = std::fs::read(folder.join("last-character.json")).ok()?;
    if bytes.len() > 1024 {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}
#[cfg(bevy_shell)]
fn saved_selection(
    folder: &std::path::Path,
    rows: &[crate::character_selection::CharacterRow],
) -> Option<crate::character_selection::SelectionAction> {
    let saved = last_character(folder)?;
    let row = rows
        .iter()
        .find(|row| row.available && row.character.character_id == saved.character)?;
    if saved
        .channel
        .as_ref()
        .is_some_and(|id| !row.channels.iter().any(|c| &c.id == id))
    {
        return None;
    }
    Some(crate::character_selection::SelectionAction::Play {
        character_id: saved.character,
        channel_id: saved.channel,
    })
}

#[cfg(bevy_shell)]
impl DeviceLogin {
    /// This hint is usable only with the current account's authenticated directory.
    pub(crate) fn returning_choice(
        &self,
        rows: &[crate::character_selection::CharacterRow],
    ) -> Option<crate::character_selection::SelectionAction> {
        saved_selection(self.folder.as_deref()?, rows)
    }
}

fn remember(
    folder: Option<&std::path::Path>,
    character: &str,
    world: Option<&str>,
    channel: Option<&str>,
) {
    if let Some(folder) = folder {
        let data = LastCharacter {
            character: character.into(),
            world: world.map(String::from),
            channel: channel.map(String::from),
        };
        if let Ok(bytes) = serde_json::to_vec(&data)
            && std::fs::write(folder.join("last-character.next"), bytes).is_ok()
        {
            let _ = std::fs::rename(
                folder.join("last-character.next"),
                folder.join("last-character.json"),
            );
        }
    }
}

impl DeviceLogin {
    /// Remembers the character and the World and Channel it entered.
    pub(crate) fn remember_entry(
        &self,
        character: &str,
        pair: &crate::character_selection::TopologySelection,
    ) {
        remember(
            self.folder.as_deref(),
            character,
            Some(&pair.world_id),
            Some(&pair.channel_id),
        );
    }

    /// The World and Channel of the last entry, for quick login only.
    pub(crate) fn saved_topology(
        &self,
        options: MiscellaneousPreferences,
    ) -> Option<crate::character_selection::TopologySelection> {
        if !options.quick_login {
            return None;
        }
        let saved = last_character(self.folder.as_ref()?)?;
        Some(crate::character_selection::TopologySelection {
            world_id: saved.world?,
            channel_id: saved.channel?,
        })
    }
}
pub struct DeviceAttempt {
    pub(super) state: tokio::sync::OwnedMutexGuard<State>,
    pub(super) vault: Arc<dyn vault::Vault>,
    #[cfg(target_os = "linux")]
    pub(super) storage_notice: Arc<AtomicBool>,
    pub(super) _lock: Option<std::fs::File>,
    pub(super) remembered: bool,
    pub(super) options: MiscellaneousPreferences,
    pub(super) folder: Option<PathBuf>,
    pub(super) journal: Arc<revocation_journal::Journal>,
}
impl DeviceAttempt {
    pub fn has_session(&self) -> bool {
        self.state.session.is_some()
    }
    pub async fn enroll(
        &mut self,
        client: &NativeLoginClient,
        token: &AccessToken,
        cancel: CancellationToken,
    ) -> Result<(), NativeLoginError> {
        if !self.options.stay_logged_in {
            return Ok(());
        }
        #[cfg(not(target_os = "linux"))]
        self.sign_out(client).await;
        #[cfg(target_os = "linux")]
        {
            if self.has_session() {
                self.sign_out(client).await;
            }
            // Platform permits one enrollment per bearer. Confirm writability before
            // choosing its class; a read probe alone cannot detect denied writes.
            if self.remembered && !self.vault.probe_write() {
                self.use_process_only();
            }
        }
        if !self.remembered {
            self.state.key = Some(SessionKey::generate()?);
        }
        let session = client
            .enroll_device(token, self.remembered, self.state.key.as_ref(), cancel)
            .await?;
        #[cfg(target_os = "linux")]
        if self.remembered {
            return self.save_for_current_login(session, None);
        }
        self.save(client, session).await
    }

    #[cfg(target_os = "linux")]
    fn use_process_only(&mut self) {
        self.storage_notice.store(true, Ordering::Release);
        self.state.storage_failed = true;
        self.state.remembered = false;
        self.remembered = false;
    }

    #[cfg(target_os = "linux")]
    fn save_for_current_login(
        &mut self,
        session: DeviceSession,
        predecessor: Option<&DeviceCredential>,
    ) -> Result<(), NativeLoginError> {
        if let Some(predecessor) = predecessor {
            self.state.pending.retain(|pending| pending != predecessor);
        }
        if self.vault.write(&session.vault_bytes()?).is_err() {
            // Keep the existing family in memory. The Platform class stays unchanged.
            self.use_process_only();
            // A timed-out store might have committed the item. Fence restart
            // without revoking the session this process still holds.
            if !self.vault.process_only()
                && !self.vault.credential_absent().unwrap_or(false)
                && let Some(folder) = &self.folder
            {
                revocation_intent::publish_intent(&folder.join(revocation_intent::INTENT_FILE))?;
                self.state.unverified_store = true;
            }
            self.journal
                .observe_process_credential(Some(&session.device_credential))?;
            if let Some(predecessor) = predecessor {
                self.journal.defer_process_rotation(predecessor)?;
            }
        } else {
            self.state.remembered = true;
        }
        self.state.session = Some(session);
        self.state.vault_clear_failed = false;
        Ok(())
    }

    fn take(&mut self) -> Result<DeviceSession, NativeLoginError> {
        if self.remembered {
            let session = self.state.session.as_ref().ok_or_else(storage_error)?;
            // A cancellation can arrive after the live vault is cleared but before
            // the Platform returns the successor. Preserve the family for replay.
            #[cfg(target_os = "linux")]
            self.journal.stage_rotation(session)?;
            #[cfg(not(target_os = "linux"))]
            self.journal.stage(&session.device_credential)?;
        }
        let session = self.state.session.take().ok_or_else(storage_error)?;
        self.remember_revocation(session.device_credential.clone());
        // Delete BEFORE the uncertain request. A crash must never reuse a consumed predecessor.
        self.clear_vault()?;
        Ok(session)
    }
    async fn save(
        &mut self,
        client: &NativeLoginClient,
        session: DeviceSession,
    ) -> Result<(), NativeLoginError> {
        if self.remembered && self.vault.write(&session.vault_bytes()?).is_err() {
            self.remember_revocation(session.device_credential);
            self.sign_out(client).await;
            #[cfg(target_os = "linux")]
            self.use_process_only();
            return Err(storage_error());
        }
        self.journal
            .observe_process_credential((!self.remembered).then_some(&session.device_credential))?;
        self.state.remembered = self.remembered;
        self.state.session = Some(session);
        self.state.vault_clear_failed = false;
        Ok(())
    }
    async fn save_rotation(
        &mut self,
        client: &NativeLoginClient,
        predecessor: &DeviceCredential,
        session: DeviceSession,
    ) -> Result<(), NativeLoginError> {
        self.state.pending.retain(|pending| pending != predecessor);
        self.save(client, session).await?;
        #[cfg(not(target_os = "linux"))]
        if self.remembered {
            self.journal.discard(predecessor)?;
        }
        Ok(())
    }

    pub async fn characters(
        &mut self,
        client: &NativeLoginClient,
        cancel: CancellationToken,
    ) -> Result<Vec<OwnerCharacter>, NativeLoginError> {
        let previous = self.take()?;
        match client.device_characters(&previous, cancel).await {
            Ok((session, characters)) => {
                self.save_rotation(client, &previous.device_credential, session)
                    .await?;
                Ok(characters)
            }
            Err(error) => {
                self.sign_out(client).await;
                Err(error)
            }
        }
    }
    pub async fn ticket(
        &mut self,
        client: &NativeLoginClient,
        cancel: CancellationToken,
    ) -> Result<NativeTicket, NativeLoginError> {
        let previous = self.take()?;
        let result = if now().is_ok_and(|when| when >= previous.idle_expires_at) {
            Err(NativeLoginError::TicketSpent)
        } else {
            client.device_ticket(&previous, cancel.clone()).await
        };
        match result {
            Ok((session, ticket)) => {
                #[cfg(target_os = "linux")]
                if self.remembered {
                    self.save_for_current_login(session, Some(&previous.device_credential))?;
                    return Ok(ticket);
                }
                self.save_rotation(client, &previous.device_credential, session)
                    .await?;
                Ok(ticket)
            }
            Err(error) => {
                // Discard local session state even when the player has already cancelled.
                self.forget_session();
                let _ = self.journal.observe_process_credential(None);
                #[cfg(not(target_os = "linux"))]
                let _ = self.clear_vault();
                tokio::select! {
                    biased;
                    () = cancel.cancelled() => Err(oteryn_platform_client::PlatformClientError::Cancelled.into()),
                    _ = tokio::time::timeout(RECOVERY_REVOCATION_TIMEOUT, self.revoke_pending(client)) => Err(error),
                }
            }
        }
    }
    pub async fn sign_out(&mut self, client: &NativeLoginClient) {
        let _ = self.revoke(client).await;
    }

    pub(super) async fn revoke(
        &mut self,
        client: &NativeLoginClient,
    ) -> Result<(), NativeLoginError> {
        #[cfg(target_os = "linux")]
        let family = self
            .state
            .session
            .as_ref()
            .map(|session| session.family_id.clone());
        #[cfg(target_os = "linux")]
        let local = self.clear_vault();
        self.forget_session();
        self.journal.observe_process_credential(None)?;
        #[cfg(not(target_os = "linux"))]
        let local = self.clear_vault();
        let remote = self.revoke_pending(client).await;
        #[cfg(target_os = "linux")]
        if remote.is_ok()
            && let Some(family) = family
        {
            self.journal.discard_family(&family, None);
        }
        local.and(remote)
    }

    fn forget_session(&mut self) {
        if let Some(session) = self.state.session.take() {
            self.remember_revocation(session.device_credential);
        }
        self.state.key = None;
        self.state.remembered = false;
    }

    /// Returns true after remote revocation, or false when durable replay is queued.
    pub(super) async fn revoke_before_vault_clear(
        &mut self,
        client: &NativeLoginClient,
    ) -> Result<bool, NativeLoginError> {
        if let Some(session) = self.state.session.take() {
            self.remember_revocation(session.device_credential);
        }
        self.state.key = None;
        self.state.remembered = false;
        let stored = match self.vault.read() {
            Ok(bytes) => bytes,
            Err(error) if error == vault::INVALID_BLOB => None,
            Err(_) => return Err(storage_error()),
        };
        let stored = stored
            .filter(|bytes| bytes.len() <= 1024)
            .and_then(|bytes| serde_json::from_slice::<DeviceSession>(&bytes).ok());
        #[cfg(target_os = "linux")]
        let family = stored.as_ref().map(|session| session.family_id.clone());
        if let Some(session) = stored {
            self.remember_revocation(session.device_credential);
        }
        if self.journal.has_folder() {
            #[cfg(not(target_os = "linux"))]
            let staged = self
                .state
                .pending
                .iter()
                .try_for_each(|credential| self.journal.stage(credential));
            #[cfg(not(target_os = "linux"))]
            staged?;
            #[cfg(target_os = "linux")]
            let deferred = self.journal.stage_sign_out(&self.state.pending)?;
            #[cfg(not(target_os = "linux"))]
            let local = self.clear_vault();
            #[cfg(target_os = "linux")]
            self.clear_remembered_vault()?;
            #[cfg(not(target_os = "linux"))]
            local?;
            self.state.pending.clear();
            #[cfg(target_os = "linux")]
            if deferred {
                // Credentials already have durable journal entries. Recovery
                // can replay them after the retired clear releases its lock.
                return Ok(false);
            }
            #[cfg(not(target_os = "linux"))]
            let remote = self.journal.replay(client, &[]).await;
            #[cfg(target_os = "linux")]
            let remote = match family {
                Some(family) => self.journal.replay_sign_out(client, &family).await,
                None => self.journal.replay(client, &[]).await,
            };
            remote.map(|()| true)
        } else {
            self.revoke_pending(client).await?;
            #[cfg(not(target_os = "linux"))]
            let local = self.clear_vault();
            #[cfg(target_os = "linux")]
            let local = self.clear_remembered_vault();
            local.map(|()| true)
        }
    }

    #[cfg(target_os = "linux")]
    fn clear_remembered_vault(&mut self) -> Result<(), NativeLoginError> {
        let result = self.vault.clear().map_err(|_| storage_error());
        self.state.vault_clear_failed = result.is_err();
        result
    }

    fn clear_vault(&mut self) -> Result<(), NativeLoginError> {
        #[cfg(not(target_os = "linux"))]
        let available = self.vault.available();
        #[cfg(target_os = "linux")]
        let available = self.remembered || self.state.remembered;
        let failed = available && self.vault.clear().is_err();
        self.state.vault_clear_failed = failed;
        if failed { Err(storage_error()) } else { Ok(()) }
    }

    fn remember_revocation(&mut self, credential: DeviceCredential) {
        if !self.state.pending.contains(&credential) {
            self.state.pending.push(credential);
        }
    }

    pub(super) async fn revoke_pending(
        &mut self,
        client: &NativeLoginClient,
    ) -> Result<(), NativeLoginError> {
        let mut index = 0;
        let mut result = Ok(());
        while let Some(credential) = self.state.pending.get(index) {
            match self.journal.revoke_queued(client, credential).await {
                Ok(()) => {
                    #[cfg(not(target_os = "linux"))]
                    if self.remembered {
                        self.journal.discard(credential)?;
                    }
                    self.state.pending.remove(index);
                }
                Err(error) => {
                    result = Err(error);
                    index += 1;
                }
            }
        }
        result
    }
    pub fn quick_selection(
        &self,
        rows: &[crate::character_selection::CharacterRow],
    ) -> Option<crate::character_selection::SelectionAction> {
        if !self.options.quick_login {
            return None;
        }
        let saved = last_character(self.folder.as_ref()?)?;
        rows.iter()
            .find(|row| row.available && row.character.character_id == saved.character)?;
        Some(crate::character_selection::SelectionAction::Play {
            character_id: saved.character,
            channel_id: None,
        })
    }
    pub fn remember_selection(&self, character: &str, channel: Option<&str>) {
        remember(self.folder.as_deref(), character, None, channel);
    }
}
