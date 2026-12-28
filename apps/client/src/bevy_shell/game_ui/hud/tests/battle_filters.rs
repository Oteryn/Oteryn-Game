//! The battle list header and its hide filters.
use super::*;

#[test]
fn docked_battle_filters_fold_and_reopen_from_persistent_header() -> TestResult {
    use super::super::super::hud_panes::BattleHeader;
    let (mut app, _, _outbox) = unstarted_app(true, None)?;
    let fold = app.world_mut().spawn(BattleHeader::Filters).id();
    let menu = app.world_mut().spawn(BattleHeader::Menu).id();
    app.update();
    for collapsed in [true, false] {
        app.world_mut().trigger(Activate { entity: fold });
        app.update();
        let battle = app
            .world()
            .resource::<super::super::super::GameRegions>()
            .battle;
        let filters = app.world().get::<Children>(battle).ok_or("battle body")?[0];
        let node = app.world().get::<Node>(filters).ok_or("filter node")?;
        assert_eq!(node.display == Display::None, collapsed);
        let menus: Vec<_> = app
            .world_mut()
            .query::<(Entity, &HudAction)>()
            .iter(app.world())
            .filter_map(|(id, action)| matches!(action.command, Command::BattleMenu).then_some(id))
            .collect();
        assert_eq!(menus, [menu]);
    }
    Ok(())
}

#[test]
fn battle_header_filters_form_the_two_reference_rows() -> TestResult {
    let (mut app, _, outbox) = app()?;
    outbox.bevy_hud_fixture(&[row(7)], None);
    app.update();
    let mut names = app.world_mut().query::<(Entity, &Name, &HudAction)>();
    let players = names
        .iter(app.world())
        .find_map(|(entity, name, _)| (name.as_str() == "battle-filter-players").then_some(entity))
        .ok_or("players filter")?;
    assert!(app.world().get::<bevy::ui::Checked>(players).is_none());
    let first = app.world().get::<ChildOf>(players).ok_or("row")?.parent();
    assert_eq!(
        app.world().get::<Node>(first).ok_or("row node")?.column_gap,
        px(2.)
    );
    let filters = app.world().get::<ChildOf>(first).ok_or("filters")?.parent();
    let rows: Vec<Vec<String>> = app
        .world()
        .get::<Children>(filters)
        .ok_or("rows")?
        .iter()
        .map(|row| {
            app.world()
                .get::<Children>(row)
                .into_iter()
                .flatten()
                .filter_map(|slot| app.world().get::<Name>(*slot))
                .map(|name| name.as_str().to_owned())
                .collect()
        })
        .collect();
    let expected: [&[&str]; 2] = [
        &[
            "players", "knight", "paladin", "druid", "sorcerer", "monk", "sort",
        ],
        &["summons", "npcs", "monsters", "non-skull", "party", "guild"],
    ];
    let expected: Vec<Vec<String>> = expected
        .iter()
        .map(|row| {
            row.iter()
                .map(|name| match *name {
                    "sort" => "battle-sort".to_owned(),
                    name => format!("battle-filter-{name}"),
                })
                .collect()
        })
        .collect();
    assert_eq!(rows, expected);
    Ok(())
}

#[test]
fn battle_header_hides_npcs_using_editor_preference() -> TestResult {
    battle_header_filter("battle-filter-npcs", 0, |list| list.hide_npcs = true)
}

#[test]
fn battle_header_hides_non_skulled_players_using_editor_preference() -> TestResult {
    battle_header_filter("battle-filter-non-skull", 1, |list| {
        list.hide_non_skull = true
    })
}

#[test]
fn battle_header_hides_party_members_using_editor_preference() -> TestResult {
    battle_header_filter("battle-filter-party", 2, |list| list.hide_party = true)
}

#[test]
fn battle_header_hides_guild_members_using_editor_preference() -> TestResult {
    use crate::play::feature_0017_attack::view::GuildFilter;
    battle_header_filter("battle-filter-guild", 3, |list| {
        list.guild = GuildFilter::OutsideGuild
    })
}

#[test]
fn battle_header_hide_guild_keeps_players_with_unknown_membership() -> TestResult {
    let player = WorldSpatialEntity {
        kind: EntityKind::Player,
        ..row(7)
    };
    let (mut app, mut commands, outbox) = app()?;
    outbox.bevy_hud_fixture(&[player], None);
    app.update();
    assert!(attack_control(&mut app, player.entity).is_some());

    let button = app
        .world_mut()
        .query::<(Entity, &Name, &HudAction)>()
        .iter(app.world())
        .find_map(|(id, name, action)| {
            (name.as_str() == "battle-filter-guild"
                && matches!(action.command, Command::BattleFilter(_)))
            .then_some(id)
        })
        .ok_or("guild filter")?;
    app.world_mut().trigger(Activate { entity: button });
    {
        let mut host = app.world_mut().non_send_mut::<HostOwner>();
        let host = &mut *host;
        host.settings
            .sync_battle_lists(&host.play.as_ref().ok_or("play")?.link);
    }
    app.update();
    assert!(
        attack_control(&mut app, player.entity).is_some(),
        "the quick filter must keep players whose guild membership is unavailable"
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn battle_header_hides_summons_using_editor_preference() -> TestResult {
    battle_header_filter("battle-filter-summons", 4, |list| list.hide_summons = true)
}

#[test]
fn battle_header_hides_knights_using_editor_preference() -> TestResult {
    battle_header_filter("battle-filter-knight", 3, |list| {
        list.hidden_vocations.insert(4);
    })
}

fn battle_header_filter(
    key: &str,
    hidden: usize,
    configure: impl FnOnce(&mut crate::play::feature_0017_attack::view::BattleListPreferences),
) -> TestResult {
    use crate::play::feature_0017_attack::view::BattleListPreferences;

    let actor = |id, kind| WorldSpatialEntity {
        entity: EntityRef {
            identity: [id; 16],
            generation: 7,
        },
        kind,
        ..row(7)
    };
    let rows = [
        actor(1, EntityKind::Npc),
        actor(2, EntityKind::Player),
        actor(3, EntityKind::Player),
        actor(4, EntityKind::Player),
        actor(5, EntityKind::Creature),
        actor(6, EntityKind::Player),
    ];
    let [_, non_skull, party, guild, summon, unknown_guild] = rows.map(|row| row.entity);
    let baseline = BattleListPreferences::default();
    let mut expected = baseline.clone();
    configure(&mut expected);

    let (mut app, _, outbox) = app()?;
    outbox.bevy_hud_fixture(&rows, None);
    outbox.bevy_battle_filter_facts(&rows, non_skull, party, guild, summon, unknown_guild);
    app.update();

    for enabled in [true, false] {
        let button = app
            .world_mut()
            .query::<(Entity, &Name, &HudAction)>()
            .iter(app.world())
            .find_map(|(id, name, action)| {
                (name.as_str() == key && matches!(action.command, Command::BattleFilter(_)))
                    .then_some(id)
            })
            .ok_or_else(|| format!("missing header filter {key}"))?;
        app.world_mut().trigger(Activate { entity: button });
        {
            let mut host = app.world_mut().non_send_mut::<HostOwner>();
            let host = &mut *host;
            let link = &host.play.as_ref().ok_or("play")?.link;
            let wanted = if enabled { &expected } else { &baseline };
            assert_eq!(&host.settings.preferences.battle_lists[0], wanted, "{key}");
            host.settings.sync_battle_lists(link);
            assert_eq!(&link.battle_list_preferences()[0], wanted, "{key}");
        }
        app.update();
        for (index, row) in rows.iter().enumerate() {
            assert_eq!(
                attack_control(&mut app, row.entity).is_none(),
                enabled && index == hidden,
                "{key} changed visibility of row {index}"
            );
        }
    }
    Ok(())
}
