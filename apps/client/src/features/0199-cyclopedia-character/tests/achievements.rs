use super::*;
use crate::play::play_channel;
use oteryn_client_runtime::account_achievements::{
    AccountAchievementRow, AccountAchievementsResult,
};
use oteryn_client_runtime::cyclopedia_character::achievements::{AchievementPage, decode_request};

#[test]
fn character_achievements_use_the_targeted_adapter_and_server_metadata() -> Result<(), &'static str>
{
    let (link, mut commands, outbox) = play_channel();
    outbox.cyclopedia_character_initialize(true);
    link.cyclopedia_character_request(Intent::Achievements);
    let attempt = outbox
        .take_test_character_read(&mut commands)
        .ok_or("command")?;
    let command = attempt.command();
    assert_eq!(command.kind, 388);
    assert_eq!(
        decode_request(&command.payload)
            .map_err(|_| "request")?
            .target,
        None
    );
    outbox.finish_test_character_read(
        attempt,
        GatedCommandResult {
            command_id: 1,
            status: CommandStatus::Accepted,
            server_sequence: 1,
            payload: AchievementPage {
                character: [1; 16],
                name: "Test Hero".into(),
                page: AccountAchievementsResult {
                    total_points: 7,
                    fact_count: 1,
                    page: 0,
                    has_more: false,
                    rows: vec![AccountAchievementRow {
                        key: "oteryn:achievement/explorer".into(),
                        name: "Explorer".into(),
                        description: "Explore a new place".into(),
                        grade: 1,
                        points: 7,
                        earned_at: 1234,
                        secret: true,
                    }],
                },
            }
            .encode()
            .map_err(|_| "page")?,
        },
    )?;
    let panel = link.cyclopedia_character_panel();
    assert!(panel.achievements.catalog.ready);
    let rows = oteryn_client_ui::account_achievements::catalog_rows(&panel.achievements.catalog);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].earned_at, 1234);
    assert!(rows[0].secret);
    assert_eq!(
        panel.achievement_profile,
        Some(([1; 16], "Test Hero".into()))
    );
    Ok(())
}

#[test]
fn t092_selecting_achievement_tab_loads_filterable_server_catalog() -> Result<(), &'static str> {
    use oteryn_client_runtime::cyclopedia_character::CharacterTab;
    use oteryn_client_ui::account_achievements::{
        AchievementFilter, AchievementSort, catalog_rows,
    };
    let (link, mut commands, outbox) = play_channel();
    outbox.cyclopedia_character_initialize(true);
    link.cyclopedia_character_request(Intent::SelectTab(CharacterTab::Achievements));
    let attempt = outbox
        .take_test_character_read(&mut commands)
        .ok_or("command")?;
    let command = attempt.command();
    assert_eq!(
        decode_request(&command.payload)
            .map_err(|_| "targeted catalog request")?
            .page,
        0
    );
    let rows = [
        ("Regular", false, 1),
        ("Secret", true, 9),
        ("Hidden trail", true, 4),
    ]
    .into_iter()
    .map(|(name, secret, points)| AccountAchievementRow {
        key: format!(
            "oteryn:achievement/{}",
            name.to_lowercase().replace(' ', "_")
        ),
        name: name.into(),
        description: "Server achievement".into(),
        grade: 1,
        points,
        earned_at: i64::from(points),
        secret,
    })
    .collect();
    outbox.finish_test_character_read(
        attempt,
        GatedCommandResult {
            command_id: 1,
            status: CommandStatus::Accepted,
            server_sequence: 1,
            payload: AchievementPage {
                character: [1; 16],
                name: "Hero".into(),
                page: AccountAchievementsResult {
                    total_points: 14,
                    fact_count: 3,
                    page: 0,
                    has_more: false,
                    rows,
                },
            }
            .encode()
            .map_err(|_| "encode")?,
        },
    )?;
    let mut panel = link.cyclopedia_character_panel();
    assert!(panel.achievements.catalog.ready);
    let catalog = &mut panel.achievements.catalog;
    catalog.filter = AchievementFilter::Secret;
    catalog.sort = AchievementSort::Points;
    assert_eq!(
        catalog_rows(catalog)
            .iter()
            .map(|r| r.name.as_str())
            .collect::<Vec<_>>(),
        ["Secret", "Hidden trail"]
    );
    catalog.filter = AchievementFilter::Regular;
    assert_eq!(catalog_rows(catalog)[0].name, "Regular");
    catalog.filter = AchievementFilter::All;
    catalog.search = "trail".into();
    assert_eq!(catalog_rows(catalog)[0].name, "Hidden trail");
    Ok(())
}

#[test]
fn cyclopedia_achievement_queue_discards_superseded_filter_and_page_replies()
-> Result<(), &'static str> {
    use crate::play::feature_0199_cyclopedia_character::input::is_cyclopedia_command;
    use oteryn_client_runtime::cyclopedia_character::achievements::Completion;

    let (link, mut commands, outbox) = play_channel();
    let uuid = "01890a5d-ac96-774b-bcce-b302099a8058";
    let character =
        oteryn_platform_client::native_login::parse_uuid_v7(uuid).ok_or("own Character UUID")?;
    link.world_channels(uuid, "", &[]);
    outbox.cyclopedia_character_initialize_with_capabilities(true, false, true);
    crate::play::mailbox::lock(&outbox.0)
        .cyclopedia_character
        .open = true;

    let reply = |sequence, name: &str, page| -> Result<GatedCommandResult, &'static str> {
        let payload = AchievementPage {
            character,
            name: name.into(),
            page: AccountAchievementsResult {
                fact_count: 1,
                total_points: 7,
                page,
                rows: vec![AccountAchievementRow {
                    key: "oteryn:achievement/explorer".into(),
                    name: "Explorer".into(),
                    description: "Explore a new place".into(),
                    grade: 1,
                    points: 7,
                    earned_at: 1234,
                    secret: false,
                }],
                has_more: false,
            },
        }
        .encode()
        .map_err(|_| "encoded achievement reply")?;
        Ok(GatedCommandResult {
            command_id: sequence,
            server_sequence: sequence,
            status: CommandStatus::Accepted,
            payload,
        })
    };
    let mut capture = |payload: [u8; 2]| {
        let attempt = outbox
            .take_test_character_read(&mut commands)
            .ok_or("feature command")?;
        let command = attempt.command();
        assert_eq!((command.capability, command.kind), (738, 6478));
        assert_eq!(command.payload, payload);
        assert!(is_cyclopedia_command(command));
        Ok::<_, &'static str>(attempt)
    };

    link.cyclopedia_character_request(Intent::Achievements);
    let completed = capture([0, 0])?;
    link.cyclopedia_character_request(Intent::AchievementPage {
        completion: Completion::All,
        page: 0,
    });
    outbox.finish_test_character_read(completed, reply(1, "Old filter", 0)?)?;
    assert!(
        link.cyclopedia_character_panel()
            .achievements
            .page
            .is_none()
    );

    let all_first = capture([2, 0])?;
    link.cyclopedia_character_request(Intent::AchievementPage {
        completion: Completion::All,
        page: 1,
    });
    outbox.finish_test_character_read(all_first, reply(2, "Old page", 0)?)?;
    assert!(
        link.cyclopedia_character_panel()
            .achievements
            .page
            .is_none()
    );

    let all_next = capture([2, 1])?;
    outbox.finish_test_character_read(all_next, reply(3, "Test Hero", 1)?)?;
    let panel = link.cyclopedia_character_panel();
    assert_eq!(
        panel.achievement_profile,
        Some((character, "Test Hero".into()))
    );
    assert_eq!(panel.achievement_completion, Some(Completion::All));
    assert_eq!(
        panel.achievements.page.as_ref().map(|page| page.page),
        Some(1)
    );
    Ok(())
}

#[test]
fn room_return_achievement_tab_uses_character_awards()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    room_return_achievements(false)
}

#[test]
fn room_return_achievement_refresh_uses_character_awards()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    room_return_achievements(true)
}

fn room_return_achievements(refresh: bool) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(check_room_return_achievements(refresh))
        })?
        .join()
        .map_err(|_| "room return scenario panicked")?
}

async fn check_room_return_achievements(
    refresh: bool,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use crate::play::mailbox::lock;
    use oteryn_client_runtime::cyclopedia_character::{CharacterTab, achievements::Completion};
    use oteryn_session::activity_scope::{
        ActivityScope, ActivityScopeSnapshot, encode_activity_scope,
    };

    let (link, commands, outbox) = play_channel();
    let uuid = "01890a5d-ac96-774b-bcce-b302099a8058";
    let character =
        oteryn_platform_client::native_login::parse_uuid_v7(uuid).ok_or("own Character UUID")?;
    link.world_channels(uuid, "", &[]);
    {
        let mut mailbox = lock(&outbox.0);
        mailbox.cyclopedia_character.open = true;
        if refresh {
            mailbox.cyclopedia_character.tab = CharacterTab::Achievements;
        }
    }
    let scope = ActivityScopeSnapshot {
        handoff: return_id(3),
        source_session: return_id(1),
        session: return_id(2),
        scope: ActivityScope::Channel {
            world: return_id(4),
            channel: return_id(5),
        },
        scope_generation: 2,
        connection_generation: 1,
        lease_generation: 2,
        selection: vec![117, 199, 738],
        requires_ack: false,
    };
    let scope_snapshot = encode_activity_scope(&scope).map_err(|_| "room return scope")?;
    let mut sent = Vec::new();
    let selection_at_boundary = std::sync::OnceLock::new();
    crate::play::run_session(
        AchievementRoomReturn {
            gate: Default::default(),
            link: &link,
            character,
            phase: 0,
            scope_snapshot,
            selection_at_boundary: &selection_at_boundary,
            sent: &mut sent,
        },
        commands,
        outbox,
    )
    .await;

    let panel = link.cyclopedia_character_panel();
    assert!(panel.open);
    assert_eq!(panel.achievement_completion, Some(Completion::Completed));
    let page = panel
        .achievements
        .page
        .ok_or("displayed achievement page")?;
    let names: Vec<_> = page.rows.iter().map(|row| row.name.as_str()).collect();
    assert_eq!(
        (sent.as_slice(), names.as_slice()),
        (&[(738, 6478, vec![0, 0])][..], &["Character award"][..])
    );
    assert_eq!(selection_at_boundary.get(), Some(&(false, None)));
    Ok(())
}

fn return_id(last_byte: u8) -> [u8; 16] {
    let mut id = [0; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id[15] = last_byte;
    id
}

struct AchievementRoomReturn<'a> {
    gate: oteryn_session::LogoutGate,
    link: &'a crate::play::PlayLink,
    character: [u8; 16],
    phase: u8,
    scope_snapshot: Vec<u8>,
    selection_at_boundary: &'a std::sync::OnceLock<(
        bool,
        Option<oteryn_client_runtime::cyclopedia_character::achievements::Completion>,
    )>,
    sent: &'a mut Vec<(u32, u32, Vec<u8>)>,
}

impl crate::play::Stepper for AchievementRoomReturn<'_> {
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

    fn game_session_id(&self) -> Option<[u8; 16]> {
        Some(return_id(if self.phase == 0 { 1 } else { 2 }))
    }

    fn feature_snapshot(&self, domain: u32) -> Option<Vec<u8>> {
        (self.phase != 0 && domain == oteryn_session::activity_scope::STATE_DOMAIN_ACTIVITY_SCOPE)
            .then(|| self.scope_snapshot.clone())
    }

    fn feature_selected(&self, capability: u32) -> bool {
        use oteryn_client_runtime::cyclopedia_character::CharacterTab;

        // This negotiation read pauses the initializer at the 738 publication boundary.
        // On the split publication path, the shell can already see 199 here.
        if capability == 738 && self.phase == 2 {
            self.selection_at_boundary.get_or_init(|| {
                let panel = self.link.cyclopedia_character_panel();
                // Both the shell tab entry and Refresh on this tab submit SelectTab.
                assert!(
                    self.link.cyclopedia_character_request(Intent::SelectTab(
                        CharacterTab::Achievements,
                    ))
                );
                (panel.selected, panel.achievement_completion)
            });
        }
        matches!(capability, 117 | 199 | 738)
    }

    async fn serve(&mut self, _: std::time::Duration) -> Result<(), oteryn_session::SessionError> {
        use oteryn_client_runtime::cyclopedia_character::achievements::Completion;
        match self.phase {
            0 => {
                assert_eq!(
                    self.link
                        .cyclopedia_character_panel()
                        .achievement_completion,
                    Some(Completion::Completed)
                );
                self.phase = 1;
                Err(oteryn_session::SessionError::ActivityScopeChanged)
            }
            1 => {
                self.link.scope_presented(return_id(2));
                self.phase = 2;
                Ok(())
            }
            _ => Err(oteryn_session::SessionError::SessionUnusable),
        }
    }

    async fn feature(
        &mut self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
    ) -> Result<GatedCommandResult, oteryn_session::SessionError> {
        self.sent
            .push((command.capability, command.kind, command.payload.clone()));
        let (key, name) = if command.kind == 388 {
            ("other", "Other character's award")
        } else {
            ("self", "Character award")
        };
        let payload = AchievementPage {
            character: self.character,
            name: "Test Hero".into(),
            page: AccountAchievementsResult {
                fact_count: 1,
                total_points: 7,
                page: 0,
                has_more: false,
                rows: vec![AccountAchievementRow {
                    key: format!("oteryn:achievement/{key}"),
                    name: name.into(),
                    description: "Earned achievement".into(),
                    grade: 1,
                    points: 7,
                    earned_at: 1234,
                    secret: false,
                }],
            },
        }
        .encode()
        .map_err(|_| oteryn_session::SessionError::SessionUnusable)?;
        Ok(GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload,
        })
    }

    fn drain(&mut self) -> Vec<oteryn_session::SessionEvent> {
        Vec::new()
    }

    async fn step(
        &mut self,
        _: oteryn_session::StepDirection,
    ) -> Result<oteryn_session::StepOutcome, oteryn_session::SessionError> {
        Err(oteryn_session::SessionError::SessionUnusable)
    }

    async fn combat(
        &mut self,
        _: crate::combat_input::CombatCommand,
    ) -> Result<crate::combat_input::CombatReport, oteryn_session::SessionError> {
        Err(oteryn_session::SessionError::SessionUnusable)
    }

    async fn logout(
        &mut self,
    ) -> Result<Option<oteryn_session::LogoutResult>, oteryn_session::SessionError> {
        Ok(None)
    }
}

#[path = "achievements_logout.rs"]
mod achievements_logout;
