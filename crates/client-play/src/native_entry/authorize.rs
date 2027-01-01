use super::*;
use crate::character_selection::{ChannelChoice, CharacterRow, SelectionAction, TopologySelection};
use oteryn_platform_client::native_login::DeviceRefusal;

pub(super) async fn services_token(
    client: &NativeLoginClient,
    config: &NativeLoginConfig,
    cancellation: CancellationToken,
) -> Result<oteryn_platform_client::native_login::AccessToken, GameplayEntryError> {
    access_token(client, config, cancellation, true).await
}

async fn access_token(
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
    #[cfg(any(test, feature = "test-support"))]
    crate::coin_shop::delivery_tests::pause(crate::coin_shop::delivery_tests::Point::OAuth);
    if cancellation.is_cancelled() || !(config.open_browser)(url.as_str()) {
        return Err(rejected(PublicClass::RetryLogin));
    }
    let flow = IdentityFlow::new(state, config.callback_timeout);
    let code = redirect
        .await_code(&flow, client.website(), cancellation.clone())
        .await
        .map_err(retry_login)?;
    #[cfg(bevy_shell)]
    if !services && let Some(trace) = &config.automation_trace {
        trace.mark(crate::automation::trace::Milestone::OauthRedirectReceived);
    }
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

#[derive(Clone, Copy)]
enum Authentication {
    Initial,
    Browser { enroll: bool },
}

struct Pinned {
    pair: TopologySelection,
    character_id: String,
    train: bool,
}

pub(super) async fn authorize(
    client: &NativeLoginClient,
    config: &NativeLoginConfig,
    cancellation: CancellationToken,
    replacement: Option<&Authorized>,
) -> Result<Authorized, GameplayEntryError> {
    let mut probes = super::picker_probes::Cache::default();
    let (mut authentication, mut pinned) = if let Some(previous) = replacement {
        (
            Authentication::Browser { enroll: false },
            Some(Pinned {
                pair: previous.pair.clone(),
                character_id: previous.character_id.clone(),
                train: previous.training_requested,
            }),
        )
    } else {
        let target = if let Some((character_id, channel_id)) = &config.channel_switch {
            Some(Pinned {
                pair: TopologySelection {
                    world_id: config
                        .switch_world
                        .as_deref()
                        .unwrap_or(&config.world_ref)
                        .to_owned(),
                    channel_id: channel_id.clone(),
                },
                character_id: character_id.clone(),
                train: false,
            })
        } else {
            None
        };
        (Authentication::Initial, target)
    };

    let directory_client = topology::client(config)?;
    let mut queued = if pinned.is_none() {
        config.training_queue.pending_target()
    } else {
        None
    };
    let mut previous = pinned
        .as_ref()
        .map(|target| target.pair.clone())
        .or_else(|| queued.clone());
    let mut quick = !config.require_character_picker;
    // Quick login enters the last World and Channel again, instead of the topology chooser.
    let mut saved = (quick && previous.is_none() && config.select_topology.is_some())
        .then(|| {
            config.device_sessions.saved_topology(
                config
                    .session_options
                    .unwrap_or_else(|| session_options(config.preference_path.as_deref())),
            )
        })
        .flatten()
        // A World typed in the login form wins over the saved pair.
        .filter(|saved| config.world_ref.is_empty() || saved.world_id == config.world_ref);
    // True until the character is chosen for a restored World and Channel.
    let mut restored = false;
    'authorize: loop {
        let directory = directory_client
            .fetch_directory(cancellation.clone())
            .await
            .map_err(topology::refusal)?;
        if let Some(saved) = saved.take() {
            if topology::resolve(&directory, &saved).is_some() {
                previous = Some(saved);
                restored = true;
            } else {
                // The last Channel is gone: the normal choosers.
                quick = false;
            }
        }
        let mut pair =
            topology::choose(&directory, config, previous.as_ref(), &cancellation).await?;
        previous = Some(pair.clone());

        check_cancel(&cancellation)?;
        if queued.take().is_some() {
            let (selection, target) = config
                .training_queue
                .next()
                .filter(|(_, target)| *target == pair)
                .ok_or_else(|| rejected(PublicClass::RetryLogin))?;
            pinned = Some(Pinned {
                pair: target,
                character_id: selection.character_id,
                train: true,
            });
        }
        let mut device = if matches!(
            authentication,
            Authentication::Initial | Authentication::Browser { enroll: true }
        ) {
            config
                .device_sessions
                .begin(
                    client,
                    config
                        .session_options
                        .unwrap_or_else(|| session_options(config.preference_path.as_deref())),
                    cancellation.clone(),
                )
                .await
                .map_err(login_rejected)?
        } else {
            None
        };
        if restored && device.is_none() {
            // Quick login needs a device attempt: the normal choosers, before the browser opens.
            restored = false;
            quick = false;
            pair = topology::choose(&directory, config, None, &cancellation).await?;
            previous = Some(pair.clone());
            check_cancel(&cancellation)?;
        }
        let token = if matches!(authentication, Authentication::Initial)
            && device.as_ref().is_some_and(|attempt| attempt.has_session())
        {
            None
        } else {
            // A background reconnect must never launch OAuth or enroll a device.
            if config.reconnect_only {
                return Err(rejected(PublicClass::AuthenticationRequired));
            }
            let bearer = access_token(client, config, cancellation.clone(), false).await?;
            check_cancel(&cancellation)?;
            if let Some(attempt) = &mut device
                && attempt
                    .enroll(client, &bearer, cancellation.clone())
                    .await
                    .is_err()
            {
                authentication = Authentication::Browser { enroll: false };
                continue 'authorize;
            }
            Some(bearer)
        };

        loop {
            check_cancel(&cancellation)?;
            let characters = if let Some(token) = &token {
                client
                    .owner_characters(token, cancellation.clone())
                    .await
                    .map_err(login_rejected)?
            } else if let Some(attempt) = &mut device {
                match attempt.characters(client, cancellation.clone()).await {
                    Ok(characters) => characters,
                    Err(error) if device_roster_fallback(&error) => {
                        authentication = Authentication::Browser { enroll: true };
                        continue 'authorize;
                    }
                    Err(error) if browser_fallback(&error, &cancellation) => {
                        authentication = Authentication::Browser { enroll: true };
                        continue 'authorize;
                    }
                    Err(error) => return Err(login_rejected(error)),
                }
            } else {
                return Err(rejected(PublicClass::RetryLogin));
            };
            let empty = characters.is_empty();
            let directory = directory_client
                .fetch_directory_as(token.as_ref(), cancellation.clone())
                .await
                .map_err(topology::refusal)?;
            let world = topology::resolve(&directory, &pair)
                .ok_or(GameplayEntryError::TopologyUnavailable)?;
            let channels = world.channels.iter().map(ChannelChoice::from).collect();
            #[cfg(bevy_shell)]
            let worlds = topology::world_names(&directory);
            let mut rows = crate::character_selection::join(characters, &directory);
            rows.retain(|row| row.available && row.character.world_id == pair.world_id);
            for row in &mut rows {
                row.channels.retain(|channel| channel.id == pair.channel_id);
            }
            // A pinned entry, as a Channel switch, already names its character.
            let explicit_id = if pinned.is_none() {
                named_character(&rows, &config.character_id)
            } else {
                String::new()
            };
            let explicit_id = explicit_id.as_str();
            let quick_choice = device
                .as_ref()
                .filter(|_| quick && pinned.is_none())
                .and_then(|attempt| attempt.quick_selection(&rows));
            if std::mem::take(&mut restored) && quick_choice.is_none() {
                // The last character cannot be chosen: the normal choosers, on this sign-in.
                quick = false;
                pair = topology::choose(&directory, config, None, &cancellation).await?;
                previous = Some(pair.clone());
                continue;
            }
            if !empty && rows.is_empty() {
                return Err(if explicit_id.is_empty() {
                    GameplayEntryError::CharacterWorldMismatch
                } else {
                    GameplayEntryError::PreselectedCharacterUnavailable
                });
            }
            check_cancel(&cancellation)?;
            let action = if let Some(target) = &pinned {
                if target.train {
                    SelectionAction::Train {
                        character_id: target.character_id.clone(),
                        channel_id: None,
                    }
                } else {
                    SelectionAction::Play {
                        character_id: target.character_id.clone(),
                        channel_id: None,
                    }
                }
            } else if let Some(selection) = quick_choice {
                selection
            } else {
                config.training_queue.clear();
                let platform = super::topology::client(config)?;
                probes
                    .select(
                        &platform,
                        &mut rows,
                        config,
                        explicit_id,
                        cancellation.clone(),
                    )
                    .await?
            };
            quick = false;
            check_cancel(&cancellation)?;
            let (action, explicit_id) = match action {
                SelectionAction::TrainMany { characters } => {
                    // A confirmed batch supplies its own explicit character selections.
                    let first = config
                        .training_queue
                        .start(&rows, characters, pair.clone())
                        .ok_or_else(|| rejected(PublicClass::RetryLogin))?;
                    (
                        SelectionAction::Train {
                            character_id: first.character_id,
                            channel_id: first.channel_id,
                        },
                        "",
                    )
                }
                action => (action, explicit_id),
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
                    if channel_id.as_ref().is_some_and(|id| id != &pair.channel_id) {
                        report_stage("selection_channel", &rejected(PublicClass::RetryLogin));
                        return Err(rejected(PublicClass::RetryLogin));
                    }
                    let selected = selection_for_ticket(&rows, explicit_id, &character_id)?;
                    let from_device = token.is_none();
                    let ticket = if let Some(token) = token {
                        client
                            .issue_native_ticket(token, cancellation.clone())
                            .await
                            .map_err(login_rejected)?
                    } else if let Some(attempt) = &mut device {
                        match attempt.ticket(client, cancellation.clone()).await {
                            Ok(ticket) => ticket,
                            Err(error) if browser_fallback(&error, &cancellation) => {
                                pinned = Some(Pinned {
                                    pair: pair.clone(),
                                    character_id,
                                    train: training_requested,
                                });
                                // Any other failure already dropped the stored family.
                                let enroll = !matches!(error, NativeLoginError::TicketSpent)
                                    && !device_roster_fallback(&error);
                                authentication = Authentication::Browser { enroll };
                                continue 'authorize;
                            }
                            Err(error) => return Err(login_rejected(error)),
                        }
                    } else {
                        return Err(rejected(PublicClass::RetryLogin));
                    };
                    return Ok(Authorized {
                        ticket,
                        from_device,
                        character_id,
                        pair,
                        character_name: selected.character.name.clone(),
                        training_requested,
                        channels,
                        #[cfg(bevy_shell)]
                        roster: rows,
                        #[cfg(bevy_shell)]
                        worlds,
                    });
                }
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
                    account_services(client, config, &cancellation).await?;
                    // The list after a lost session runs on its device sign-in only.
                    authentication = if config.reconnect_only {
                        Authentication::Initial
                    } else {
                        Authentication::Browser { enroll: true }
                    };
                    continue 'authorize;
                }
                SelectionAction::Refresh => {}
                SelectionAction::Worlds => {
                    pair = topology::choose(&directory, config, None, &cancellation).await?;
                    previous = Some(pair.clone());
                }
                SelectionAction::PreselectedCharacterUnavailable => {
                    return Err(GameplayEntryError::PreselectedCharacterUnavailable);
                }
                SelectionAction::Cancel | SelectionAction::TrainMany { .. } => {
                    return Err(rejected(PublicClass::RetryLogin));
                }
            }
        }
    }
}

fn check_cancel(cancellation: &CancellationToken) -> Result<(), GameplayEntryError> {
    if cancellation.is_cancelled() {
        return Err(rejected(PublicClass::RetryLogin));
    }
    Ok(())
}

fn device_roster_fallback(error: &NativeLoginError) -> bool {
    matches!(
        error,
        NativeLoginError::DeviceRefused(DeviceRefusal { status: 401, .. })
            | NativeLoginError::Platform(
                oteryn_platform_client::PlatformClientError::InvalidPayload
            )
    )
}

/// A failed remembered login goes to the browser, except on cancel, a release gate or the
/// Platform's source throttle, which a browser sign-in would only meet again.
fn browser_fallback(error: &NativeLoginError, cancellation: &CancellationToken) -> bool {
    !cancellation.is_cancelled()
        && !matches!(
            error,
            NativeLoginError::UpdateRequired(_)
                | NativeLoginError::Maintenance { .. }
                | NativeLoginError::DeviceRefused(DeviceRefusal { status: 429, .. })
        )
}

async fn account_services(
    client: &NativeLoginClient,
    config: &NativeLoginConfig,
    cancellation: &CancellationToken,
) -> Result<(), GameplayEntryError> {
    let mut services_session = config.device_sessions.commerce_session(
        &config.platform_url,
        &config.oauth_client_id,
        None,
    );
    match access_token(client, config, cancellation.clone(), true).await {
        Ok(services) => {
            crate::account_services::run(
                client,
                &services,
                config,
                &mut services_session,
                cancellation.clone(),
            )
            .await?;
        }
        Err(_) => {
            check_cancel(cancellation)?;
            let mut view = crate::account_services::View::default();
            view.feedback = tr!("Account services sign-in was not completed. Return to character selection to try again.").into();
            let _ =
                crate::account_services::ask(view, &config.account_services, cancellation.clone())
                    .await?;
        }
    }
    Ok(())
}

/// The id of the character the login form names, by id or by name; other text stays as typed.
fn named_character(rows: &[CharacterRow], typed: &str) -> String {
    let typed = typed.trim();
    rows.iter()
        .find(|row| row.character.character_id == typed)
        .or_else(|| {
            rows.iter()
                .find(|row| row.character.name.to_lowercase() == typed.to_lowercase())
        })
        .map_or(typed, |row| row.character.character_id.as_str())
        .to_owned()
}

/// Validate every credential request against the revalidated roster and explicit preselection.
fn selection_for_ticket<'a>(
    rows: &'a [CharacterRow],
    explicit_id: &str,
    character_id: &str,
) -> Result<&'a CharacterRow, GameplayEntryError> {
    let required_id = if explicit_id.is_empty() {
        character_id
    } else {
        explicit_id
    };
    let selected = rows
        .iter()
        .find(|row| row.available && row.character.character_id == required_id)
        .ok_or_else(|| {
            if explicit_id.is_empty() {
                rejected(PublicClass::RetryLogin)
            } else {
                GameplayEntryError::PreselectedCharacterUnavailable
            }
        })?;
    if character_id != required_id {
        return Err(rejected(PublicClass::RetryLogin));
    }
    Ok(selected)
}

/// The consuming ticket and the selection it was issued for.
pub(super) struct Authorized {
    pub ticket: NativeTicket,
    pub from_device: bool,
    pub character_id: String,
    pub pair: TopologySelection,
    pub character_name: String,
    pub training_requested: bool,
    #[cfg(bevy_shell)]
    pub roster: Vec<CharacterRow>,
    #[cfg(bevy_shell)]
    pub worlds: Vec<(String, String)>,
    pub channels: Vec<ChannelChoice>,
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

#[cfg(any(bevy_shell, test, feature = "test-support"))]
impl crate::NativeLoginConfig {
    /// Called by the explicit picker-cancel worker before it dismisses admission.
    pub fn record_picker_opt_out(&self, on_fence_recorded: impl FnOnce()) -> Result<(), String> {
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

#[cfg(any(test, feature = "test-support"))]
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
                interface_theme: Default::default(),
                startup_engine: None,
                character_sort_column: 2,
                character_sort_descending: true,
                show_character_emblems: true,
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
