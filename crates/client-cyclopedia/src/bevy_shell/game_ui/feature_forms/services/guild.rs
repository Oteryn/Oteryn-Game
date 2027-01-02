//! The guild window: its members, bank, wars and leadership as tabs of one frame.
use super::{widgets::Body, *};
use oteryn_client_ui::{guild::GuildPanel, guildhall};

const WIDTH: f32 = 640.;

/// The lists of the members tab.
const MEMBERS: usize = 0;
const INVITATIONS: usize = 1;
const RANKS: usize = 2;
/// Its form fields.
const NAME: usize = 0;
const LEVEL: usize = 1;
const NUMBER: usize = 2;
const MESSAGE: usize = 3;
/// The button that joins the guild of the chosen invitation.
const JOIN: usize = 4;

pub(super) use super::super::known::hex;

/// The last answer, or why there is none.
pub(super) fn status(selected: bool, pending: bool, feedback: &str) -> String {
    if pending {
        tr!("Waiting for the server").into()
    } else if !selected && feedback.is_empty() {
        tr!("Unavailable in this session").into()
    } else {
        feedback.into()
    }
}

pub(super) fn members(body: &mut Body) {
    body.width(WIDTH);
    body.line(body.panel, 0);
    let [left, right] = body.columns([5., 3.]);
    body.line(left, 1);
    body.list(left, MEMBERS, &[130., 90., 0.], 150.);
    let row = body.row(left);
    body.buttons(row, &[2, 3, 6]);
    let row = body.row(left);
    body.choice(row, RANKS, 160.);
    body.button(row, 10);
    body.line(right, 2);
    body.list(right, INVITATIONS, &[0.], 150.);
    let row = body.row(right);
    body.buttons(row, &[1, JOIN]);
    body.rule();
    let row = body.row(body.panel);
    body.label(row, "Name");
    body.field(row, NAME, px(200.));
    body.buttons(row, &[9, 7, 8]);
    let row = body.row(body.panel);
    body.buttons(row, &[14, 15, 11]);
    let row = body.row(body.panel);
    body.labelled(row, MESSAGE, 340.);
    body.button(row, 16);
    body.log(body.panel, 3, 50.);
    let row = body.row(body.panel);
    body.buttons(row, &[12, 13]);
    body.status(body.panel, 4);
    body.footer(&[0, 5]);
}

/// Join acts on an invitation and every other button on a member.
pub(super) fn uses(slot: usize, action: usize) -> bool {
    match slot {
        INVITATIONS => action == JOIN,
        MEMBERS => action != JOIN,
        _ => true,
    }
}

/// The name of a rank level, or its number while the guild has not named it.
fn rank(panel: &GuildPanel, level: u8) -> String {
    panel
        .own
        .as_ref()
        .and_then(|own| own.ranks.get(usize::from(level).checked_sub(1)?))
        .cloned()
        .unwrap_or_else(|| level.to_string())
}

/// The name, the title, the message and the player's own rank.
fn summary(panel: &GuildPanel) -> String {
    if !panel.selected {
        return tr!("Guild unavailable in this session").into();
    }
    let Some(own) = &panel.own else {
        return tr!("No guild").into();
    };
    let mut text = own.name.clone();
    if !own.title.is_empty() {
        text = format!("{text} — {}", own.title);
    }
    if !own.message.is_empty() {
        text = format!("{text}\n{}", own.message);
    }
    format!("{text}\n{}: {}", tr!("Rank"), rank(panel, own.own_rank))
}

pub(super) fn members_content(link: &PlayLink) -> Content {
    let panel = link.guild_panel();
    let members = panel.roster.iter().enumerate().map(|(index, member)| {
        let channel = member.channel.map(|_| {
            oteryn_client_ui::social_channel::channel_text(&panel.channel_names, member.channel)
                .to_string()
        });
        let note = [Some(member.title.clone()), channel]
            .into_iter()
            .flatten()
            .filter(|note| !note.is_empty())
            .collect::<Vec<_>>()
            .join(" — ");
        Row {
            id: hex(&member.character),
            value: (index + 1).to_string(),
            cells: vec![member.name.clone(), rank(&panel, member.level), note],
            ..default()
        }
    });
    let after = panel.roster.len() + 1;
    let invitations = panel
        .invitations
        .iter()
        .enumerate()
        .map(|(index, invitation)| Row {
            id: hex(&invitation.guild),
            value: (after + index).to_string(),
            cells: vec![invitation.name.clone()],
            ..default()
        });
    // The first row names the selector and stands for no level.
    let ranks = std::iter::once(Row {
        cells: vec![tr!("Rank").into()],
        ..default()
    })
    .chain(
        panel
            .own
            .iter()
            .flat_map(|own| (1_u8..).zip(&own.ranks))
            .map(|(level, name)| Row {
                id: level.to_string(),
                value: level.to_string(),
                cells: vec![name.clone()],
                ..default()
            }),
    );
    Content {
        lines: vec![
            summary(&panel),
            lfmt!("Roster ({}):", panel.roster.len()),
            lfmt!("Invitations ({}):", panel.invitations.len()),
            oteryn_client_ui::guild_activity::panel_lines(&panel).join("\n"),
            panel.feedback.clone().unwrap_or_default(),
        ],
        lists: vec![
            Rows {
                usage: Usage::Value(NUMBER),
                rows: members.collect(),
                ..default()
            },
            Rows {
                usage: Usage::Value(NUMBER),
                rows: invitations.collect(),
                ..default()
            },
            Rows {
                usage: Usage::Selector(LEVEL),
                rows: ranks.collect(),
                ..default()
            },
        ],
    }
}

pub(super) fn bank(body: &mut Body) {
    body.width(WIDTH);
    body.line(body.panel, 0);
    body.label(body.panel, "Your guild and open claims");
    body.list(body.panel, 0, &[0., 120.], 78.);
    let row = body.row(body.panel);
    body.buttons(row, &[3, 6]);
    let row = body.row(body.panel);
    body.labelled(row, 0, 260.);
    let row = body.row(body.panel);
    body.labelled(row, 1, 120.);
    body.buttons(row, &[1, 2, 4]);
    body.log(body.panel, 1, 130.);
    let row = body.row(body.panel);
    body.buttons(row, &[0, 5]);
    body.rule();
    let row = body.row(body.panel);
    body.labelled(row, 2, 200.);
    body.button(row, 7);
    body.status(body.panel, 2);
    body.footer(&[]);
}

pub(super) fn bank_content(link: &PlayLink) -> Content {
    let panel = link.guild_bank_panel();
    let own = link
        .guild_panel()
        .own
        .map(|own| (hex(&own.guild), own.name.clone()));
    // The balances, then the ledger and the claims, which the list below shows as rows.
    let lines: Vec<&str> = panel.summary.split("\r\n").collect();
    let balances = lines.len().min(3);
    let claims: &[(String, String)] = if panel.summary.is_empty() {
        &[]
    } else {
        &panel.claims
    };
    let ledger = lines.len().saturating_sub(claims.len()).max(balances);
    let mut rows: Vec<Row> = own
        .iter()
        .map(|(id, name)| Row {
            id: id.clone(),
            value: id.clone(),
            cells: vec![name.clone(), String::new()],
            ..default()
        })
        .collect();
    for (id, amount) in claims {
        if let Some(row) = rows.iter_mut().find(|row| row.id == *id) {
            row.cells = vec![
                row.cells.first().cloned().unwrap_or_default(),
                amount.to_string(),
            ];
            continue;
        }
        rows.push(Row {
            id: id.clone(),
            value: id.clone(),
            cells: vec![id.clone(), amount.to_string()],
            ..default()
        });
    }
    Content {
        lines: vec![
            lines
                .get(..balances)
                .map(|lines| lines.join("\r\n"))
                .unwrap_or_default(),
            lines
                .get(balances..ledger)
                .map(|lines| lines.join("\n"))
                .unwrap_or_default(),
            status(panel.selected, panel.pending, &panel.feedback),
        ],
        lists: vec![Rows {
            usage: Usage::Fills(0),
            rows,
            ..default()
        }],
    }
}

pub(super) fn wars(body: &mut Body) {
    body.width(WIDTH);
    body.line(body.panel, 0);
    body.label(body.panel, "Wars of this session");
    body.list(body.panel, 0, &[0.], 78.);
    body.label(body.panel, "Guilds you know");
    body.list(body.panel, 1, &[0.], 62.);
    let row = body.row(body.panel);
    body.labelled(row, 0, 260.);
    let row = body.row(body.panel);
    body.labelled(row, 1, 60.);
    body.labelled(row, 2, 60.);
    // The second stake stands in the form only where the server knows it.
    for stake in 3..body.layout.labels.len() {
        let row = body.row(body.panel);
        body.labelled(row, stake, 120.);
    }
    let row = body.row(body.panel);
    body.buttons(row, &[0, 1, 2, 3]);
    body.status(body.panel, 1);
    body.footer(&[]);
}

pub(super) fn wars_content(link: &PlayLink) -> Content {
    let panel = link.guild_war_panel();
    let guilds = super::super::known::known_guilds(link)
        .into_iter()
        .map(|(guild, name)| Row {
            id: hex(&guild),
            value: hex(&guild),
            cells: vec![name],
            ..default()
        });
    Content {
        lines: vec![
            panel.summary.clone(),
            status(panel.selected, panel.pending, &panel.feedback),
        ],
        lists: vec![
            Rows {
                usage: Usage::Fills(0),
                rows: panel
                    .wars
                    .iter()
                    .map(|war| Row {
                        id: war.clone(),
                        value: war.clone(),
                        cells: vec![war.clone()],
                        ..default()
                    })
                    .collect(),
                ..default()
            },
            Rows {
                usage: Usage::Fills(0),
                rows: guilds.collect(),
                ..default()
            },
        ],
    }
}

pub(super) fn leadership(body: &mut Body) {
    body.width(WIDTH);
    body.label(body.panel, "Vice leaders");
    body.list(body.panel, 0, &[180., 0.], 150.);
    body.status(body.panel, 0);
    let row = body.row(body.panel);
    body.buttons(row, &[0, 1]);
    body.status(body.panel, 1);
    body.footer(&[2]);
}

pub(super) fn leadership_content(link: &PlayLink) -> Content {
    let panel = link.guildhall_panel();
    let guild = link.guild_panel();
    let own = guildhall::leadership_guild(&guild);
    let chosen = panel.selected_successor(&guild);
    let rows: Vec<Row> = own
        .into_iter()
        .flat_map(|_| guildhall::successors(&guild))
        .map(|member| Row {
            id: hex(&member.character),
            cells: vec![member.name.clone(), rank(&guild, member.level)],
            ..default()
        })
        .collect();
    let refreshing = panel.selected && guild.pending && !panel.pending;
    let hint = if !panel.selected || panel.pending || refreshing {
        String::new()
    } else if own.is_some() && rows.is_empty() {
        tr!("No vice leaders are available").into()
    } else if own.is_some() {
        let name = chosen.map_or(tr!("Choose a vice leader"), |member| &member.name);
        format!("{}: {name}", tr!("Successor"))
    } else if guild.own.as_ref().is_some_and(|own| own.own_rank != 1) {
        tr!("Only the guild leader can transfer leadership").into()
    } else {
        tr!("Refresh the guild to load the successor roster").into()
    };
    // A question adds no row below the last answer.
    let asking = panel.pending && !panel.summary.is_empty();
    let answer = if asking {
        String::new()
    } else {
        status(panel.selected, panel.pending, &panel.feedback)
    };
    let wait = if refreshing && panel.summary.is_empty() && answer.is_empty() {
        tr!("Refreshing the guild roster")
    } else {
        ""
    };
    let answer = [panel.summary.clone(), answer, wait.into()]
        .into_iter()
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    Content {
        lines: vec![hint, answer],
        lists: vec![Rows {
            usage: Usage::Shown,
            chosen: chosen.map(|member| hex(&member.character)),
            rows,
            ..default()
        }],
    }
}

/// The session keeps the successor together with the guild revision the player saw.
pub(super) fn choose_successor(row: &Row, link: &PlayLink) {
    let guild = link.guild_panel();
    if let Some(member) = guildhall::successors(&guild).find(|m| hex(&m.character) == row.id) {
        link.guildhall_choose(member.character);
    }
}
