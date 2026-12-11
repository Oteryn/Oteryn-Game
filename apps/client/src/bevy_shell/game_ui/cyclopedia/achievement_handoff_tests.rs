use super::*;

#[test]
fn cyclopedia_handoff_preserves_displayed_achievement_activation() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let run = || -> TestResult {
                use oteryn_client_runtime::cyclopedia_character::achievements::{
                    Completion, FilteredRequest,
                };
                use oteryn_session::activity_scope::{
                    ActivityScope, ActivityScopeSnapshot, encode_activity_scope,
                };

                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?;
                let achievement_tab = Kind::Tab(Tab::Character(CharacterTab::Achievements));
                let mut failures = Vec::new();
                for (label, control, completion, page) in [
                    (
                        "Achievements",
                        Some(achievement_tab),
                        Completion::Completed,
                        0,
                    ),
                    ("Refresh", Some(Kind::Refresh), Completion::All, 0),
                    ("All", None, Completion::All, 0),
                    ("Completed", None, Completion::Completed, 0),
                    ("Not Completed", None, Completion::Incomplete, 0),
                    ("Previous", None, Completion::All, 0),
                    ("Next", None, Completion::All, 2),
                ] {
                    let (app, commands, outbox) = fixture()?;
                    let uuid = "01890a5d-ac96-774b-bcce-b302099a8058";
                    let character = oteryn_platform_client::native_login::parse_uuid_v7(uuid)
                        .ok_or("own Character UUID")?;
                    app.world()
                        .non_send::<HostOwner>()
                        .play
                        .as_ref()
                        .ok_or("play")?
                        .link
                        .world_channels(uuid, "", &[]);
                    let scope = encode_activity_scope(&ActivityScopeSnapshot {
                        handoff: achievement_scope_id(3),
                        source_session: achievement_scope_id(1),
                        session: achievement_scope_id(2),
                        scope: ActivityScope::Channel {
                            world: achievement_scope_id(4),
                            channel: achievement_scope_id(5),
                        },
                        scope_generation: 2,
                        connection_generation: 1,
                        lease_generation: 2,
                        selection: vec![117, 199, 738],
                        requires_ack: false,
                    })
                    .map_err(|_| "encode room return")?;
                    let mut sent = Vec::new();
                    let mut activated = false;
                    ACHIEVEMENT_APP.set(Some(app));
                    runtime.block_on(crate::play::run_session(
                        AchievementHandoff {
                            gate: Default::default(),
                            character,
                            phase: 0,
                            scope,
                            control,
                            label,
                            activated: &mut activated,
                            sent: &mut sent,
                        },
                        commands,
                        outbox,
                    ));
                    ACHIEVEMENT_APP.set(None);
                    assert!(activated, "{label} did not reach the presentation boundary");
                    let expected = [(
                        738,
                        6478,
                        FilteredRequest {
                            completion,
                            page,
                            target: None,
                        }
                        .encode(),
                    )];
                    if sent != expected {
                        failures.push((label, sent, expected));
                    }
                }
                assert!(
                    failures.is_empty(),
                    "destination requests (actual, expected): {failures:?}"
                );
                Ok(())
            };
            run().map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "achievement handoff scenario panicked")??;
    Ok(())
}

fn achievement_scope_id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

thread_local! {
    // The fixture is polled on the Bevy thread. Stepper itself must be Send.
    static ACHIEVEMENT_APP: std::cell::RefCell<Option<App>> = const { std::cell::RefCell::new(None) };
}

struct AchievementHandoff<'a> {
    gate: oteryn_session::LogoutGate,
    character: [u8; 16],
    phase: u8,
    scope: Vec<u8>,
    control: Option<Kind>,
    label: &'static str,
    activated: &'a mut bool,
    sent: &'a mut Vec<(u32, u32, Vec<u8>)>,
}

impl AchievementHandoff<'_> {
    fn activate_widget(app: &mut App, control: Option<Kind>, label: &str) {
        use bevy::{ui::InteractionDisabled, ui_widgets::Button};

        let world = app.world_mut();
        let button = world
            .query_filtered::<(Entity, Option<&Control>, &Children), (With<Button>, Without<InteractionDisabled>)>()
            .iter(world)
            .find_map(|(entity, binding, children)| {
                let matches = if let Some(kind) = control {
                    binding.is_some_and(|binding| binding.kind == kind)
                } else {
                    children
                        .iter()
                        .any(|child| world.get::<Text>(child).is_some_and(|text| text.0 == label))
                };
                matches.then_some(entity)
            });
        assert!(button.is_some(), "enabled {label} widget absent");
        if let Some(entity) = button {
            world.trigger(Activate { entity });
        }
    }

    fn advance(&mut self, app: &mut App) -> Result<(), oteryn_session::SessionError> {
        use oteryn_session::SessionError;

        let achievement_tab = Kind::Tab(Tab::Character(CharacterTab::Achievements));
        if self.phase < 3 {
            app.update();
            if self.control != Some(achievement_tab) {
                let (control, label) = match self.phase {
                    0 => (Some(achievement_tab), "Achievements"),
                    1 => (None, "All"),
                    _ => (None, "Next"),
                };
                Self::activate_widget(app, control, label);
                self.phase += 1;
                return Ok(());
            }
            self.phase = 3;
        }
        if self.phase == 3 {
            app.update();
            self.phase = 4;
            return Err(SessionError::ActivityScopeChanged);
        }
        if self.phase == 4 {
            {
                let mut owner = app.world_mut().non_send_mut::<HostOwner>();
                let play = owner.play.as_mut().ok_or(SessionError::SessionUnusable)?;
                assert!(play.view.gameplay_input_blocked(&play.link));
                play.view
                    .tick(&play.link)
                    .map_err(|_| SessionError::SessionUnusable)?;
                assert!(!play.view.gameplay_input_blocked(&play.link));
                let live = play.link.cyclopedia_character_panel();
                assert!(live.open && !live.selected && live.achievement_completion.is_none());
            }
            // Activate the still-rendered source control before destination initialization.
            Self::activate_widget(app, self.control, self.label);
            *self.activated = true;
            self.phase = 5;
            return Ok(());
        }
        Err(SessionError::SessionUnusable)
    }

    fn respond(
        &mut self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
    ) -> Result<GatedCommandResult, oteryn_session::SessionError> {
        use oteryn_client_runtime::{
            account_achievements::{AccountAchievementRow, AccountAchievementsResult},
            cyclopedia_character::achievements::{AchievementPage, FilteredRequest, SELECTOR},
        };
        use oteryn_session::SessionError;

        let filtered = (command.capability, command.kind) == (738, 6478);
        let legacy = (command.capability, command.kind) == (199, 388)
            && command.payload.first() == Some(&SELECTOR);
        if self.phase == 5 && (filtered || legacy) {
            self.sent
                .push((command.capability, command.kind, command.payload.clone()));
        }
        let mut result = GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Rejected,
            payload: vec![],
        };
        if filtered {
            let request = FilteredRequest::decode(&command.payload)
                .map_err(|_| SessionError::SessionUnusable)?;
            let has_more = self.phase < 4;
            result.status = CommandStatus::Accepted;
            result.payload = AchievementPage {
                character: self.character,
                name: "Test Hero".into(),
                page: AccountAchievementsResult {
                    page: u32::from(request.page),
                    has_more,
                    fact_count: 192,
                    total_points: 192,
                    rows: (0..if has_more { 64 } else { 0 })
                        .map(|index| AccountAchievementRow {
                            key: format!("oteryn:achievement/room_return_{}_{index}", request.page),
                            name: "Room Return".into(),
                            description: "Achievement fixture".into(),
                            grade: 1,
                            points: 1,
                            earned_at: 1,
                            secret: false,
                        })
                        .collect(),
                },
            }
            .encode()
            .map_err(|_| SessionError::SessionUnusable)?;
        }
        Ok(result)
    }
}

impl crate::play::Stepper for AchievementHandoff<'_> {
    fn set_logout_gate(&mut self, gate: oteryn_session::LogoutGate) {
        self.gate = gate;
    }

    async fn feature_exchange(
        &mut self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
        _: Option<crate::play::feature_0195_weapon_proficiency::protocol::receipt::SubmissionStamp>,
        progress: &oteryn_session::ExchangeProgress,
    ) -> Result<GatedCommandResult, oteryn_session::SessionError> {
        crate::play::feature_local_account_achievements::protocol::test_support::character_exchange(
            self.gate.clone(),
            command,
            progress,
            self.feature(command),
        )
        .await
    }

    fn feature_selected(&self, capability: u32) -> bool {
        matches!(capability, 117 | 199 | 738)
    }

    fn game_session_id(&self) -> Option<[u8; 16]> {
        Some(achievement_scope_id(if self.phase < 4 { 1 } else { 2 }))
    }

    fn feature_snapshot(&self, domain: u32) -> Option<Vec<u8>> {
        (self.phase >= 4 && domain == oteryn_session::activity_scope::STATE_DOMAIN_ACTIVITY_SCOPE)
            .then(|| self.scope.clone())
    }

    fn serve(
        &mut self,
        _: std::time::Duration,
    ) -> impl Future<Output = Result<(), oteryn_session::SessionError>> + Send {
        std::future::ready(ACHIEVEMENT_APP.with_borrow_mut(|app| {
            self.advance(
                app.as_mut()
                    .ok_or(oteryn_session::SessionError::SessionUnusable)?,
            )
        }))
    }

    fn feature(
        &mut self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
    ) -> impl Future<Output = Result<GatedCommandResult, oteryn_session::SessionError>> + Send {
        std::future::ready(self.respond(command))
    }

    fn drain(&mut self) -> Vec<oteryn_session::SessionEvent> {
        vec![]
    }

    fn step(
        &mut self,
        _: oteryn_session::StepDirection,
    ) -> impl Future<Output = Result<oteryn_session::StepOutcome, oteryn_session::SessionError>> + Send
    {
        std::future::ready(Err(oteryn_session::SessionError::SessionUnusable))
    }

    fn combat(
        &mut self,
        _: crate::combat_input::CombatCommand,
    ) -> impl Future<
        Output = Result<crate::combat_input::CombatReport, oteryn_session::SessionError>,
    > + Send {
        std::future::ready(Err(oteryn_session::SessionError::SessionUnusable))
    }

    fn logout(
        &mut self,
    ) -> impl Future<
        Output = Result<Option<oteryn_session::LogoutResult>, oteryn_session::SessionError>,
    > + Send {
        std::future::ready(Ok(None))
    }
}
