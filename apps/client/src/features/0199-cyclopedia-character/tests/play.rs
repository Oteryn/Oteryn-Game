use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};
use oteryn_client_ui::cyclopedia_character::{
    CyclopediaCharacterPanel, Intent, apply_result, request,
};
#[test]
fn controls_encode_exact_request_and_reply_and_refusal_are_visible() {
    let mut p = CyclopediaCharacterPanel {
        selected: true,
        offset: 258,
        limit: 20,
        ..Default::default()
    };
    let c = request(&mut p, Intent::Tab).unwrap_or_else(|| unreachable!());
    assert_eq!(c.payload, [1, 2, 1, 20]);
    let ok = GatedCommandResult {
        command_id: 1,
        status: CommandStatus::Accepted,
        server_sequence: 1,
        payload: oteryn_client_runtime::cyclopedia_character::TabView::GeneralStats(
            Default::default(),
        )
        .encode()
        .unwrap_or_else(|_| unreachable!()),
    };
    assert!(apply_result(&mut p, &ok));
    assert!(p.result.is_some());
    assert!(request(&mut p, Intent::Tab).is_some());
    let refused = GatedCommandResult {
        status: CommandStatus::Rejected,
        ..ok
    };
    assert!(!apply_result(&mut p, &refused));
    assert!(p.feedback.is_some());
}

#[test]
fn character_statistics_decode_real_general_and_combat_results() -> Result<(), &'static str> {
    use crate::combat_input::PlayCommand;
    use crate::play::play_channel;
    use oteryn_client_runtime::cyclopedia_character::{
        CharacterTab, GeneralStats, TabView,
        combat::{CombatStat, CombatStats},
    };
    use oteryn_client_ui::cyclopedia_character::panel_text;
    let (link, mut incoming, outbox) = play_channel();
    outbox.cyclopedia_character_initialize(true);
    let general = TabView::GeneralStats(GeneralStats {
        level: 20,
        experience: 98800,
        magic_level: 4,
        skills: [10, 11, 12, 13, 14, 15, 16],
        stamina_minutes: 2400,
        offline_training_minutes: 720,
        last_vitals: Some((365, 150)),
    })
    .encode()
    .map_err(|_| "general stats encode")?;
    link.cyclopedia_character_request(Intent::Tab);
    assert!(
        matches!(incoming.try_recv(), Ok(PlayCommand::Feature(c)) if c.kind == 388 && c.payload[0] == 1)
    );
    outbox.cyclopedia_character_result(&GatedCommandResult {
        command_id: 1,
        status: CommandStatus::Accepted,
        server_sequence: 1,
        payload: general,
    });
    let text = panel_text(&link.cyclopedia_character_panel());
    assert!(text.contains("Level: 20"));
    assert!(text.contains("Health: 365"));
    assert!(text.contains("Mana: 150"));
    for tab in [
        CharacterTab::Offence,
        CharacterTab::Defence,
        CharacterTab::Misc,
    ] {
        let mut stats = CombatStats::new(tab, 100, 2, 3).map_err(|_| "combat stats")?;
        for key in CombatStat::for_tab(tab) {
            if !matches!(key, CombatStat::CriticalChance) {
                stats.set(*key, 0).map_err(|_| "set")?;
            }
        }
        let mut panel = CyclopediaCharacterPanel {
            selected: true,
            tab,
            ..Default::default()
        };
        request(&mut panel, Intent::Tab).ok_or("tab command")?;
        assert!(apply_result(
            &mut panel,
            &GatedCommandResult {
                command_id: 2,
                status: CommandStatus::Accepted,
                server_sequence: 2,
                payload: TabView::Combat(stats)
                    .encode()
                    .map_err(|_| "combat encode")?,
            }
        ));
        let text = panel_text(&panel);
        assert!(!text.contains("server page:"));
        if tab == CharacterTab::Offence {
            assert!(text.contains("CriticalChance: unavailable"));
        }
    }
    Ok(())
}

#[test]
fn statistics_reject_malformed_results_and_keep_unknown_distinct_from_zero()
-> Result<(), &'static str> {
    use oteryn_client_runtime::cyclopedia_character::{
        CharacterTab, GeneralStats, TabView,
        combat::{CombatStat, CombatStats},
    };
    let general = TabView::GeneralStats(GeneralStats::default())
        .encode()
        .map_err(|_| "encode")?;
    let result = |payload| GatedCommandResult {
        command_id: 1,
        status: CommandStatus::Accepted,
        server_sequence: 1,
        payload,
    };
    let mut panel = CyclopediaCharacterPanel {
        selected: true,
        result: Some("previous view".into()),
        ..Default::default()
    };
    let apply = |panel: &mut CyclopediaCharacterPanel, reply: &GatedCommandResult| {
        assert!(request(panel, Intent::Tab).is_some());
        apply_result(panel, reply)
    };
    for end in 0..general.len() {
        assert!(!apply(&mut panel, &result(general[..end].to_vec())));
        assert_eq!(panel.result.as_deref(), Some("previous view"));
    }
    let mut unknown_with_value = general.clone();
    unknown_with_value[34] = 1;
    assert!(!apply(&mut panel, &result(unknown_with_value)));
    let mut invalid_tag = general.clone();
    invalid_tag[33] = 2;
    assert!(!apply(&mut panel, &result(invalid_tag)));
    assert!(apply(&mut panel, &result(general)));
    assert!(
        panel
            .result
            .as_deref()
            .is_some_and(|text| text.contains("Health: unavailable"))
    );
    let mut combat = CombatStats::new(CharacterTab::Defence, 100, 2, 3).map_err(|_| "combat")?;
    combat
        .set(CombatStat::AbsorbPhysical, -12500)
        .map_err(|_| "signed resistance")?;
    combat.set(CombatStat::Armor, 0).map_err(|_| "known zero")?;
    let encoded = TabView::Combat(combat)
        .encode()
        .map_err(|_| "combat encode")?;
    assert!(
        !apply(&mut panel, &result(encoded.clone())),
        "reply must match requested tab"
    );
    panel.tab = CharacterTab::Defence;
    assert!(apply(&mut panel, &result(encoded.clone())));
    let text = panel.result.as_deref().ok_or("rendered stats")?;
    assert!(text.contains("AbsorbPhysical: -1.2500%"));
    assert!(text.contains("Armor: 0"));
    assert!(text.contains("Dodge: unavailable"));
    for end in 0..encoded.len() {
        assert!(!apply(&mut panel, &result(encoded[..end].to_vec())));
    }
    let mut trailing = encoded;
    trailing.push(0);
    assert!(!apply(&mut panel, &result(trailing)));
    Ok(())
}

#[path = "achievements.rs"]
mod achievements;
#[path = "gallery.rs"]
mod gallery;
#[path = "item_summary.rs"]
mod item_summary;
#[path = "misc.rs"]
mod misc;
#[path = "navigation.rs"]
mod navigation;
#[path = "protection.rs"]
mod protection;
#[path = "sanctions.rs"]
mod sanctions;

#[test]
fn blessings_dialog_requests_self_and_reduces_the_real_server_reply()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::{combat_input::PlayCommand, play::play_channel};
    use oteryn_client_runtime::cyclopedia_character::{CharacterTab, StoreSummary, TabView};
    let (link, mut incoming, outbox) = play_channel();
    link.blessings_request();
    assert!(incoming.try_recv().is_err());
    outbox.cyclopedia_character_initialize(true);
    link.blessings_request();
    let command = incoming.try_recv()?;
    assert!(
        matches!(command, PlayCommand::Feature(c) if c.capability == 199 && c.kind == 388 && c.payload == [CharacterTab::StoreSummary as u8, 0, 0, 20])
    );
    link.blessings_request();
    assert!(incoming.try_recv().is_err());
    let payload = TabView::StoreSummary(StoreSummary {
        blessings: vec!["oteryn:blessing.twist_of_fate".into()],
        permanent_prey_slots: 0,
        prey_wildcards: 0,
        hirelings: 0,
    })
    .encode()
    .map_err(|_| "encode store")?;
    outbox.cyclopedia_character_result(&GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload,
    });
    let panel = link.blessings_panel();
    assert!(panel.text().contains("Twist Of Fate"));
    assert!(!panel.pending);
    assert!(link.cyclopedia_character_panel().store.is_none());
    link.blessings_request();
    assert!(incoming.try_recv().is_ok());
    outbox.cyclopedia_character_result(&GatedCommandResult {
        command_id: 2,
        server_sequence: 2,
        status: CommandStatus::Rejected,
        payload: vec![],
    });
    assert!(link.blessings_panel().text().contains("refused"));
    assert!(link.blessings_panel().text().contains("Twist Of Fate"));
    Ok(())
}

#[test]
fn blessings_shortcut_opens_dedicated_state_and_rejects_repeat()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    let (link, mut incoming, outbox) = crate::play::play_channel();
    outbox.cyclopedia_character_initialize(true);
    let event = |repeat| NormalizedInputEvent::Key {
        code: KeyCode::new(69).unwrap_or_else(|_| unreachable!()),
        state: ButtonState::Pressed,
        modifiers: Modifiers::one(Modifier::Control)
            .with(Modifier::Alt)
            .with(Modifier::Shift),
        repeat,
    };
    assert!(link.cyclopedia_character_input(&[event(false)]));
    assert!(link.blessings_panel().open);
    assert!(incoming.try_recv().is_ok());
    assert!(!link.cyclopedia_character_input(&[event(true)]));
    assert!(incoming.try_recv().is_err());
    outbox.cyclopedia_character_initialize(false);
    assert!(!link.blessings_panel().open);
    assert!(!link.blessings_panel().pending);
    Ok(())
}

#[cfg(feature = "qualification-replay")]
#[path = "e2e_p12b.rs"]
mod e2e_p12b;

#[path = "visibility.rs"]
mod visibility;
#[path = "profile.rs"]
mod profile;

#[path = "history.rs"]
mod history;

#[path = "augments.rs"]
mod augments;
#[path = "offence.rs"]
mod offence;

#[test]
fn native_general_stats_controls_include_confirmed_vocation()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::play_channel;
    use oteryn_client_runtime::cyclopedia_character::{GeneralStats, TabExtension, TabView};
    let (link, mut incoming, outbox) = play_channel();
    outbox.cyclopedia_character_initialize(true);
    outbox.cyclopedia_character_extensions(true, false);
    link.cyclopedia_character_request(Intent::Tab);
    assert!(
        matches!(incoming.try_recv()?, crate::combat_input::PlayCommand::Feature(c) if c.kind == 388)
    );
    outbox.cyclopedia_character_result(&GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: TabView::GeneralStats(GeneralStats::default())
            .encode_extended(&TabExtension {
                vocation_id: Some(7),
                deaths: None,
            })
            .map_err(|e| format!("{e:?}"))?,
    });
    let panel = link.cyclopedia_character_panel();
    let cards = oteryn_client_ui::cyclopedia_character::overview_cards(&panel);
    let native_cards: Vec<_> = (0
        ..crate::play::feature_0199_cyclopedia_character::view::native::OVERVIEW_CARD_COUNT)
        .zip(cards)
        .map(|(_, card)| card)
        .collect();
    assert!(native_cards.contains(&("Vocation", "Elite Knight".into())));
    assert_eq!(native_cards.len(), 15);
    Ok(())
}

#[test]
fn native_achievement_paging_uses_the_achievement_adapter() -> Result<(), Box<dyn std::error::Error>>
{
    use crate::play::feature_0199_cyclopedia_character::view::native;
    use oteryn_client_runtime::account_achievements::{
        AccountAchievementRow, AccountAchievementsResult,
    };
    use oteryn_client_runtime::cyclopedia_character::achievements::{
        AchievementPage, decode_request,
    };
    let mut panel = CyclopediaCharacterPanel {
        selected: true,
        target: Some([2; 16]),
        ..Default::default()
    };
    request(&mut panel, Intent::Achievements).ok_or("open achievements")?;
    let reply = |page, more| -> Result<GatedCommandResult, Box<dyn std::error::Error>> {
        Ok(GatedCommandResult {
            command_id: 1,
            status: CommandStatus::Accepted,
            server_sequence: 1,
            payload: AchievementPage {
                character: [2; 16],
                name: "Test Hero".into(),
                page: AccountAchievementsResult {
                    total_points: 64,
                    fact_count: 64,
                    page,
                    rows: if more {
                        (0..64)
                            .map(|i| AccountAchievementRow {
                                key: format!("oteryn:achievement/entry_{i}"),
                                name: format!("Entry {i}"),
                                description: "A confirmed feat".into(),
                                grade: 1,
                                points: 1,
                                earned_at: 1,
                                secret: false,
                            })
                            .collect()
                    } else {
                        vec![]
                    },
                    has_more: more,
                },
            }
            .encode()
            .map_err(|e| format!("{e:?}"))?,
        })
    };
    assert!(apply_result(&mut panel, &reply(0, true)?));
    let command = native::submit(
        &mut panel,
        113,
        ["0", "20", "02020202020202020202020202020202"],
    )
    .ok_or("next page")?;
    assert_eq!(
        command.payload.first(),
        Some(&128),
        "achievement adapter selector"
    );
    let decoded = decode_request(&command.payload).map_err(|e| format!("{e:?}"))?;
    assert_eq!(decoded.page, 1);
    assert_eq!(decoded.target, Some([2; 16]));
    assert!(apply_result(&mut panel, &reply(1, false)?));
    let command = native::submit(
        &mut panel,
        112,
        ["0", "20", "02020202020202020202020202020202"],
    )
    .ok_or("previous page")?;
    assert_eq!(
        decode_request(&command.payload)
            .map_err(|e| format!("{e:?}"))?
            .page,
        0
    );
    Ok(())
}

#[test]
fn reopened_character_form_preserves_target_and_page_on_next_action() -> Result<(), &'static str> {
    use crate::play::feature_0199_cyclopedia_character::view::native;
    use oteryn_client_runtime::cyclopedia_character::CharacterTab;
    for target in [None, Some([0xab; 16])] {
        let mut panel = CyclopediaCharacterPanel {
            selected: true,
            target,
            tab: CharacterTab::RecentDeaths,
            offset: 40,
            limit: 10,
            result: Some("retained rows".into()),
            ..Default::default()
        };
        let fields = native::initial_character_fields(&panel);
        let command = native::submit(&mut panel, 102, fields.each_ref().map(String::as_str))
            .ok_or("refresh retained page")?;
        assert_eq!(panel.target, target);
        assert_eq!(panel.offset, 40);
        assert_eq!(panel.limit, 10);
        assert_eq!((command.capability, command.kind), (199, 388));
        assert_eq!(&command.payload[..4], &[2, 40, 0, 10]);
        if let Some(target) = target {
            assert_eq!(&command.payload[4..], &target);
        }
    }
    Ok(())
}
