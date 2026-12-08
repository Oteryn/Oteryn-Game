use super::*;
use crate::character_selection::CharacterRow;
use oteryn_platform_client::native_login::DeviceRefusal;

pub(super) async fn access_token(
    client: &NativeLoginClient,
    config: &NativeLoginConfig,
    cancellation: CancellationToken,
    services: bool,
) -> Result<oteryn_platform_client::native_login::AccessToken, GameplayEntryError> {
    if cancellation.is_cancelled() {
        return Err(rejected(PublicClass::RetryLogin));
    }
    let mut entropy = [0_u8; 32];
    secure_random(&mut entropy).map_err(retry_login)?;
    let pkce = PkceMaterial::from_entropy(&entropy).map_err(retry_login)?;
    let mut nonce = [0_u8; 16];
    secure_random(&mut nonce).map_err(retry_login)?;
    let state = StateNonce::new(
        nonce
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>(),
    )
    .map_err(retry_login)?;
    let redirect = LoopbackRedirect::bind().await.map_err(retry_login)?;
    let redirect_uri = redirect.redirect_uri();
    let url = if services {
        client.account_services_authorization_url(&redirect_uri, state.as_str(), pkce.challenge())
    } else {
        client.authorization_url(&redirect_uri, state.as_str(), pkce.challenge())
    }
    .map_err(|_| GameplayEntryError::InvalidConfiguration)?;
    #[cfg(test)]
    crate::coin_shop::delivery_tests::pause(crate::coin_shop::delivery_tests::Point::OAuth);
    if cancellation.is_cancelled() || !(config.open_browser)(url.as_str()) {
        return Err(rejected(PublicClass::RetryLogin));
    }
    let flow = IdentityFlow::new(state, config.callback_timeout);
    let code = redirect
        .await_code(&flow, cancellation.clone())
        .await
        .map_err(retry_login)?;
    super::challenge::exchange(
        client,
        config,
        code.expose().expose(),
        pkce.verifier().expose(),
        &redirect_uri,
        cancellation.clone(),
    )
    .await
}

pub(super) async fn authorize(
    client: &NativeLoginClient,
    config: &NativeLoginConfig,
    cancellation: CancellationToken,
) -> Result<Authorized, GameplayEntryError> {
    let mut device = config
        .device_sessions
        .begin(
            client,
            config
                .session_options
                .unwrap_or_else(|| session_options(config.preference_path.as_deref())),
            cancellation.clone(),
        )
        .await
        .map_err(login_rejected)?;
    let mut token = if device.as_ref().is_some_and(|attempt| attempt.has_session()) {
        None
    } else {
        Some(access_token(client, config, cancellation.clone(), false).await?)
    };
    if let Some(bearer) = token.take() {
        token = Some(
            enroll_or_fresh_browser(client, config, &mut device, bearer, cancellation.clone())
                .await?,
        );
    }
    let mut quick = !config.require_character_picker;
    let directory_client = directory_client(config)?;
    let (selected, channel_id, training_requested, _roster, preselection) = loop {
        let characters = if let Some(token) = &token {
            client
                .owner_characters(token, cancellation.clone())
                .await
                .map_err(login_rejected)?
        } else if let Some(attempt) = &mut device {
            match attempt.characters(client, cancellation.clone()).await {
                Ok(characters) => characters,
                Err(_) => {
                    let fresh = access_token(client, config, cancellation.clone(), false).await?;
                    let fresh = if attempt
                        .enroll(client, &fresh, cancellation.clone())
                        .await
                        .is_err()
                    {
                        access_token(client, config, cancellation.clone(), false).await?
                    } else {
                        fresh
                    };
                    let characters = client
                        .owner_characters(&fresh, cancellation.clone())
                        .await
                        .map_err(login_rejected)?;
                    token = Some(fresh);
                    characters
                }
            }
        } else {
            return Err(rejected(PublicClass::RetryLogin));
        };
        let directory = directory_client
            .fetch_directory_as(token.as_ref(), cancellation.clone())
            .await
            .map_err(retry_login)?;
        let rows = crate::character_selection::join(characters, &directory);
        use crate::character_selection::SelectionAction;
        // A queued training character is itself the explicit selection; the login
        // preselection only binds the first, interactive choice.
        let mut queued = false;
        let action =
            if quick && let Some((character_id, channel_id)) = config.channel_switch.clone() {
                // chsw: the switch's fresh admission; the selection check below still requires the
                // target to be a listed Channel of the character's World.
                SelectionAction::Play {
                    character_id,
                    channel_id: Some(channel_id),
                }
            } else if let Some(selection) = config.training_queue.next() {
                queued = true;
                SelectionAction::Train {
                    character_id: selection.character_id,
                    channel_id: selection.channel_id,
                }
            } else if quick
                && let Some(selection) = device
                    .as_ref()
                    .and_then(|attempt| attempt.quick_selection(&rows))
            {
                selection
            } else {
                config.training_queue.clear();
                let selector = config.select_character.clone();
                let preselect = config.character_id.clone();
                let cancel = cancellation.clone();
                let shown = rows.clone();
                tokio::task::spawn_blocking(move || selector(&shown, &preselect, cancel))
                    .await
                    .map_err(retry_login)?
            };
        quick = false;
        let action = match action {
            SelectionAction::TrainMany { characters } => {
                let first = config
                    .training_queue
                    .start(&rows, characters)
                    .ok_or_else(|| rejected(PublicClass::RetryLogin))?;
                queued = true;
                SelectionAction::Train {
                    character_id: first.character_id,
                    channel_id: first.channel_id,
                }
            }
            action => action,
        };
        let training_requested = matches!(&action, SelectionAction::Train { .. });
        match action {
            SelectionAction::Play {
                character_id,
                channel_id,
            }
            | SelectionAction::Train {
                character_id,
                channel_id,
            } => {
                let roster = rows.clone();
                let preselection = if queued {
                    String::new()
                } else {
                    config.character_id.clone()
                };
                let selected = selection_for_ticket(
                    rows,
                    &preselection,
                    &character_id,
                    channel_id.as_deref(),
                )?;
                break (
                    selected,
                    channel_id,
                    training_requested,
                    roster,
                    preselection,
                );
            }
            SelectionAction::TrainMany { .. } => return Err(rejected(PublicClass::RetryLogin)),
            SelectionAction::Create => {
                let url = crate::web_links::destination_url(
                    &config.platform_url,
                    "account/characters/create",
                )
                .ok_or(GameplayEntryError::InvalidConfiguration)?;
                if !(config.open_browser)(&url) {
                    return Err(rejected(PublicClass::RetryLogin));
                }
            }
            SelectionAction::AccountServices => {
                let mut services_session = config.device_sessions.commerce_session(
                    &config.platform_url,
                    &config.oauth_client_id,
                    None,
                );
                let services = access_token(client, config, cancellation.clone(), true).await;
                match services {
                    Ok(services) => {
                        crate::account_services::run(
                            client,
                            &services,
                            config,
                            &mut services_session,
                            cancellation.clone(),
                        )
                        .await?
                    }
                    Err(_) => {
                        let mut view = crate::account_services::View::default();
                        view.feedback = tr!("Account services sign-in was not completed. Return to character selection to try again.").into();
                        let _ = crate::account_services::ask(
                            view,
                            &config.account_services,
                            cancellation.clone(),
                        )
                        .await?;
                    }
                }
                // Visiting account services may outlive the normal token; acquire fresh game-only authority.
                let fresh = access_token(client, config, cancellation.clone(), false).await?;
                let fresh = enroll_or_fresh_browser(
                    client,
                    config,
                    &mut device,
                    fresh,
                    cancellation.clone(),
                )
                .await?;
                token = Some(fresh);
            }
            SelectionAction::Refresh => {}
            SelectionAction::PreselectedCharacterUnavailable => {
                return Err(GameplayEntryError::PreselectedCharacterUnavailable);
            }
            // The UI schedules revocation on explicit Cancel or Escape. The selector
            // also returns Cancel on timeout or shutdown, which only ends admission.
            SelectionAction::Cancel => return Err(rejected(PublicClass::RetryLogin)),
        }
    };
    let character_id = selected.character.character_id;
    let mut character_name = selected.character.name;
    let mut channels = selected.channels;
    let mut from_device = false;
    let ticket = if let Some(token) = token {
        client
            .issue_native_ticket(token, cancellation)
            .await
            .map_err(login_rejected)?
    } else if let Some(attempt) = &mut device {
        match attempt.ticket(client, cancellation.clone()).await {
            Ok(ticket) => {
                from_device = true;
                ticket
            }
            Err(
                NativeLoginError::TicketSpent
                | NativeLoginError::DeviceRefused(DeviceRefusal { status: 401, .. })
                | NativeLoginError::Platform(
                    oteryn_platform_client::PlatformClientError::InvalidPayload,
                ),
            ) => {
                let (ticket, selected) = fresh_ticket(
                    client,
                    config,
                    &preselection,
                    &character_id,
                    channel_id.as_deref(),
                    cancellation,
                )
                .await?;
                character_name = selected.character.name;
                channels = selected.channels;
                ticket
            }
            Err(error) => return Err(login_rejected(error)),
        }
    } else {
        return Err(rejected(PublicClass::RetryLogin));
    };
    if let Some(attempt) = &device {
        attempt.remember_selection(&character_id, channel_id.as_deref());
    }
    Ok(Authorized {
        ticket,
        from_device,
        character_id,
        channel_id,
        character_name,
        training_requested,
        channels,
        preselection,
        #[cfg(bevy_shell)]
        roster: _roster,
    })
}

/// Validates every selection against the roster before either kind of ticket is requested.
fn selection_for_ticket(
    rows: Vec<CharacterRow>,
    explicit_id: &str,
    character_id: &str,
    channel_id: Option<&str>,
) -> Result<CharacterRow, GameplayEntryError> {
    let explicit = !explicit_id.is_empty();
    let required_id = if explicit { explicit_id } else { character_id };
    let Some(selected) = rows
        .into_iter()
        .find(|row| row.available && row.character.character_id == required_id)
    else {
        return Err(if explicit {
            GameplayEntryError::PreselectedCharacterUnavailable
        } else {
            rejected(PublicClass::RetryLogin)
        });
    };
    if character_id != required_id
        || channel_id.is_some_and(|id| !selected.channels.iter().any(|channel| channel.id == id))
    {
        return Err(rejected(PublicClass::RetryLogin));
    }
    Ok(selected)
}

/// The consuming ticket and the selection it was issued for.
pub(super) struct Authorized {
    pub ticket: NativeTicket,
    pub from_device: bool,
    pub character_id: String,
    pub channel_id: Option<String>,
    pub character_name: String,
    pub training_requested: bool,
    #[cfg(bevy_shell)]
    pub roster: Vec<crate::character_selection::CharacterRow>,
    /// The Channels of the selected World, as the directory listed them (chsw, capability 513).
    pub channels: Vec<crate::character_selection::ChannelChoice>,
    /// The explicit selection a refreshed ticket must match: the login
    /// preselection, or none for a queued training character.
    preselection: String,
}

impl Authorized {
    pub(super) async fn refresh_ticket(
        &mut self,
        client: &NativeLoginClient,
        config: &NativeLoginConfig,
        cancel: CancellationToken,
    ) -> Result<(), GameplayEntryError> {
        let (ticket, selected) = fresh_ticket(
            client,
            config,
            &self.preselection,
            &self.character_id,
            self.channel_id.as_deref(),
            cancel,
        )
        .await?;
        self.ticket = ticket;
        self.from_device = false;
        self.character_name = selected.character.name;
        self.channels = selected.channels;
        Ok(())
    }
}

async fn fresh_ticket(
    client: &NativeLoginClient,
    config: &NativeLoginConfig,
    preselection: &str,
    character_id: &str,
    channel_id: Option<&str>,
    cancel: CancellationToken,
) -> Result<(NativeTicket, CharacterRow), GameplayEntryError> {
    let fresh = access_token(client, config, cancel.clone(), false).await?;
    let characters = client
        .owner_characters(&fresh, cancel.clone())
        .await
        .map_err(login_rejected)?;
    let directory = directory_client(config)?
        .fetch_directory_as(Some(&fresh), cancel.clone())
        .await
        .map_err(retry_login)?;
    let rows = crate::character_selection::join(characters, &directory);
    let selected = selection_for_ticket(rows, preselection, character_id, channel_id)?;
    let ticket = client
        .issue_native_ticket(fresh, cancel)
        .await
        .map_err(login_rejected)?;
    Ok((ticket, selected))
}

fn directory_client(
    config: &NativeLoginConfig,
) -> Result<oteryn_platform_client::PlatformClient, GameplayEntryError> {
    let platform = PlatformClientConfig::new(&config.platform_url)
        .map_err(|_| GameplayEntryError::InvalidConfiguration)?;
    oteryn_platform_client::PlatformClient::new(platform)
        .map_err(|_| GameplayEntryError::InvalidConfiguration)
}

async fn enroll_or_fresh_browser(
    client: &NativeLoginClient,
    config: &NativeLoginConfig,
    device: &mut Option<crate::device_login::DeviceAttempt>,
    token: oteryn_platform_client::native_login::AccessToken,
    cancel: CancellationToken,
) -> Result<oteryn_platform_client::native_login::AccessToken, GameplayEntryError> {
    if let Some(attempt) = device
        && attempt
            .enroll(client, &token, cancel.clone())
            .await
            .is_err()
    {
        // Never reuse the OAuth bearer of an uncertain enrollment. Do not loop enrollment.
        return access_token(client, config, cancel, false).await;
    }
    Ok(token)
}

fn session_options(
    preference_path: Option<&std::path::Path>,
) -> crate::play::MiscellaneousPreferences {
    preference_path
        .and_then(|path| {
            crate::play::MiscellaneousPreferences::read(
                &path.with_extension("session-options.json"),
            )
            .ok()
        })
        .unwrap_or_default()
}

#[cfg(any(bevy_shell, test))]
impl crate::NativeLoginConfig {
    /// Called by the explicit picker-cancel worker before it dismisses admission.
    pub(crate) fn record_picker_opt_out(
        &self,
        on_fence_recorded: impl FnOnce(),
    ) -> Result<(), String> {
        self.device_sessions
            .block_remembered()
            .map_err(|error| error.to_string())?;
        on_fence_recorded();
        if let Some(path) = &self.preference_path {
            crate::play::MiscellaneousPreferences::disable_remember_device_at(
                &path.with_extension("session-options.json"),
            )
            .map_err(|error| error.to_string())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod session_options_tests {
    use super::session_options;
    use crate::play::{MiscellaneousPreferences, SettingsState};

    #[test]
    fn admission_reads_session_options_from_selected_preference_path()
    -> Result<(), Box<dyn std::error::Error>> {
        let fixture = tempfile::tempdir()?;
        let folder = fixture.path().join("admission-options");
        std::fs::create_dir_all(&folder)?;
        let result = (|| -> Result<(), Box<dyn std::error::Error>> {
            let first = folder.join("isolated.json");
            let second = folder.join("other.json");
            let global = MiscellaneousPreferences::load();
            let flags = MiscellaneousPreferences {
                startup_engine: None,
                character_sort_column: 2,
                character_sort_descending: true,
                stay_logged_in: !global.stay_logged_in,
                remember_device: !global.remember_device,
                quick_login: !global.quick_login,
                confirm_logout: false,
                confirm_exit: false,
            };
            flags.save(&first.with_extension("session-options.json"))?;
            MiscellaneousPreferences::default()
                .save(&second.with_extension("session-options.json"))?;
            assert_eq!(session_options(Some(&first)), flags);
            assert_eq!(
                session_options(Some(&first)),
                SettingsState::new(Some(first.clone()))
                    .preferences
                    .miscellaneous
            );
            assert_eq!(
                session_options(Some(&second)),
                MiscellaneousPreferences::default()
            );
            assert_eq!(session_options(None), MiscellaneousPreferences::default());
            assert_eq!(
                session_options(Some(&folder.join("missing.json"))),
                MiscellaneousPreferences::default()
            );
            std::fs::write(first.with_extension("session-options.json"), b"invalid")?;
            assert_eq!(
                session_options(Some(&first)),
                MiscellaneousPreferences::default()
            );
            Ok(())
        })();
        fixture.close()?;
        result
    }
}
