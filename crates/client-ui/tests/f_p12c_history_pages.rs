use oteryn_client_runtime::cyclopedia_character::{CharacterTab, KillStatus};
use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};
use oteryn_client_ui::cyclopedia_character::{
    CyclopediaCharacterPanel, Intent, TabExtensions, apply_result, history_rows, panel_text,
    request,
};

// Literal command-result bodies keep the fixture independent of the server encoder.
// The extended death row uses the field order in cyclopedia-character-v1.md.
const DEATH: &[u8] =
    b"\x02\x01\x00\x05\0\0\0\0\0\0\0\x0fDied at Level 8\x08\0\0\0\x05Pvpci\x06Mirela\x01";
const UNJUSTIFIED_KILL: &[u8] = b"\x03\x01\x00\x07\0\0\0\0\0\0\0\x01\x0bKilled Ada.";
const WAR_KILL: &[u8] = b"\x03\x01\x00\x06\0\0\0\0\0\0\0\x02\x0bKilled Ben.";
const EMPTY_KILL_PAGE: &[u8] = b"\x03\0\0";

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
        (5, 8, "Pvpci", "Mirela", true)
    );
    assert!(panel_text(&panel).contains(
        "5: Died at Level 8 (level 8, killed by Pvpci, most damage Mirela, unjustified)"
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
    for (index, (intent, offset, payload, rendered)) in [
        (
            Intent::SelectTab(CharacterTab::RecentPvpKills),
            0,
            UNJUSTIFIED_KILL,
            Some((
                7,
                KillStatus::Unjustified,
                "Killed Ada.",
                "Unjustified: Killed Ada.",
            )),
        ),
        (
            Intent::Next,
            1,
            WAR_KILL,
            Some((
                6,
                KillStatus::GuildWar,
                "Killed Ben.",
                "Guild war: Killed Ben.",
            )),
        ),
        (Intent::Next, 2, EMPTY_KILL_PAGE, None),
        (
            Intent::Previous,
            1,
            WAR_KILL,
            Some((
                6,
                KillStatus::GuildWar,
                "Killed Ben.",
                "Guild war: Killed Ben.",
            )),
        ),
    ]
    .into_iter()
    .enumerate()
    {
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
            assert!(text.contains(label));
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
