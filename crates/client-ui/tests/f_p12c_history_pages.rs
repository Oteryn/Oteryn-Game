use oteryn_client_runtime::cyclopedia_character::{CharacterTab, KillStatus};
use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};
use oteryn_client_ui::cyclopedia_character::{
    CyclopediaCharacterPanel, Intent, TabExtensions, apply_result, history_rows, panel_text,
    request,
};
use oteryn_client_ui::cyclopedia_death_details::history_label;

// Command 388 reply bodies captured by the P12c PostgreSQL dispatch tests.
const DEATH: &[u8] = b"\x02\x01\x00\x95\x85i\x5c\xa2\x01\x00\x00\x19Died at Level 50 by Pvpci2\x00\x00\x00\x05Pvpci\x05Pvpcj\x01";
const PVP_PAGES: [&[u8]; 4] = [
    b"\x03\x01\x00\x17gi\x5c\xa2\x01\x00\x00\x01\x0dKilled Pvpck.",
    b"\x03\x01\x00\x16gi\x5c\xa2\x01\x00\x00\x02\x0dKilled Pvpcj.",
    b"\x03\x01\x00\x16gi\x5c\xa2\x01\x00\x00\x01\x0dKilled Pvpci.",
    b"\x03\x00\x00",
];

#[test]
fn extended_death_page_renders_both_attacker_names_and_unjustified_flag() -> Result<(), &'static str>
{
    let mut panel = CyclopediaCharacterPanel {
        selected: true,
        limit: 1,
        extensions: TabExtensions {
            death_details: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let query = request(&mut panel, Intent::SelectTab(CharacterTab::RecentDeaths))
        .ok_or("death page request")?;
    assert_eq!(
        (query.kind, query.payload.as_slice()),
        (388, &[2, 0, 0, 1][..])
    );
    assert!(apply_result(&mut panel, &reply(1, DEATH)));
    let rows = history_rows(&panel);
    let [row] = rows.as_slice() else {
        return Err("expected exactly one death");
    };
    let death = row.death.as_ref().ok_or("extended death details")?;
    assert_eq!(
        (
            row.at,
            death.level,
            death.killer.as_str(),
            death.most_damage.as_str(),
            death.unjustified
        ),
        (1_796_846_749_077, 50, "Pvpci", "Pvpcj", true)
    );
    assert_eq!(
        history_label(row),
        "1796846749077\tDeath\t50\tPvpci\tPvpcj\tYes\tDied at Level 50 by Pvpci"
    );
    assert!(panel_text(&panel).contains(
        "1796846749077: Died at Level 50 by Pvpci (level 50, killed by Pvpci, most damage Pvpcj, unjustified)"
    ));
    Ok(())
}

#[test]
fn pvp_history_renders_statuses_and_replaces_rows_at_page_boundaries() -> Result<(), &'static str> {
    let mut panel = CyclopediaCharacterPanel {
        selected: true,
        limit: 1,
        ..Default::default()
    };
    let expected = [
        Some((
            1_796_846_741_271,
            KillStatus::Unjustified,
            "Killed Pvpck.",
            "Unjustified",
        )),
        Some((
            1_796_846_741_270,
            KillStatus::GuildWar,
            "Killed Pvpcj.",
            "Guild war",
        )),
        Some((
            1_796_846_741_270,
            KillStatus::Unjustified,
            "Killed Pvpci.",
            "Unjustified",
        )),
        None,
    ];
    for (index, (intent, offset)) in [
        (Intent::SelectTab(CharacterTab::RecentPvpKills), 0),
        (Intent::Next, 1),
        (Intent::Next, 2),
        (Intent::Next, 3),
        (Intent::Previous, 2),
    ]
    .into_iter()
    .enumerate()
    {
        let payload = PVP_PAGES[usize::from(offset)];
        let rendered = expected[usize::from(offset)];
        let query = request(&mut panel, intent).ok_or("PvP page request")?;
        assert_eq!(query.payload, [3, offset, 0, 1]);
        assert!(apply_result(&mut panel, &reply(index as u64 + 1, payload)));
        assert_eq!(panel.displayed_offset, Some(u16::from(offset)));
        let rows = history_rows(&panel);
        let text = panel_text(&panel);
        assert_eq!(rows.len(), usize::from(rendered.is_some()));
        if let Some((at, status, name, label)) = rendered {
            assert_eq!(
                (rows[0].at, rows[0].status, rows[0].description.as_str()),
                (at, Some(status), name)
            );
            assert_eq!(history_label(rows[0]), format!("{at}\t{label}\t{name}"));
            assert!(text.contains(&format!("{label}: {name}")));
        } else {
            assert!(!text.contains("Killed "));
        }
    }
    Ok(())
}

fn reply(id: u64, payload: &[u8]) -> GatedCommandResult {
    GatedCommandResult {
        command_id: id,
        server_sequence: id,
        status: CommandStatus::Accepted,
        payload: payload.to_vec(),
    }
}
