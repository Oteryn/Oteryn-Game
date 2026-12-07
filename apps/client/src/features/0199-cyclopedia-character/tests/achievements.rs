use super::*;
use crate::combat_input::PlayCommand;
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
    let Ok(PlayCommand::Feature(command)) = commands.try_recv() else {
        return Err("command");
    };
    assert_eq!(command.kind, 388);
    assert_eq!(
        decode_request(&command.payload)
            .map_err(|_| "request")?
            .target,
        None
    );
    outbox.cyclopedia_character_result(&GatedCommandResult {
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
    });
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
    let Ok(PlayCommand::Feature(command)) = commands.try_recv() else {
        return Err("command");
    };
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
    outbox.cyclopedia_character_result(&GatedCommandResult {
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
    });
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
    outbox.cyclopedia_character_initialize(true);
    outbox.cyclopedia_achievement_filter_initialize(true);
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
    let capture = |commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
                   payload: [u8; 2]| {
        let PlayCommand::Feature(command) = outbox
            .poll_cyclopedia_command(commands)
            .map_err(|_| "feature command")?
        else {
            return Err("expected a feature command");
        };
        assert_eq!((command.capability, command.kind), (738, 6478));
        assert_eq!(command.payload, payload);
        assert!(is_cyclopedia_command(&command));
        outbox
            .start_cyclopedia_exchange(&command)
            .ok_or("started exchange")
    };

    link.cyclopedia_character_request(Intent::Achievements);
    let completed = capture(&mut commands, [0, 0])?;
    link.cyclopedia_character_request(Intent::AchievementPage {
        completion: Completion::All,
        page: 0,
    });
    outbox.cyclopedia_reply(completed, &reply(1, "Old filter", 0)?);
    assert!(
        link.cyclopedia_character_panel()
            .achievements
            .page
            .is_none()
    );

    let all_first = capture(&mut commands, [2, 0])?;
    link.cyclopedia_character_request(Intent::AchievementPage {
        completion: Completion::All,
        page: 1,
    });
    outbox.cyclopedia_reply(all_first, &reply(2, "Old page", 0)?);
    assert!(
        link.cyclopedia_character_panel()
            .achievements
            .page
            .is_none()
    );

    let all_next = capture(&mut commands, [2, 1])?;
    outbox.cyclopedia_reply(all_next, &reply(3, "Test Hero", 1)?);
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
