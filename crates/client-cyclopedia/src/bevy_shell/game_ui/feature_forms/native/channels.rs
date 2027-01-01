//! The chat windows outside the console: the own private channel with the invitations, the
//! public rooms and the party's room.
use super::*;
use crate::bevy_shell::ui::sheet;
use oteryn_client_runtime::chat_public_channels::ChatRoom;
use oteryn_client_ui::chat_public_channels::room_name;

pub(super) static PRIVATE: Window = Window {
    width: 540.,
    footer: &[],
    model: private,
    build: build_private,
    adjust: None,
};
pub(super) static PUBLIC: Window = Window {
    width: 540.,
    footer: &[],
    model: public,
    build: build_public,
    adjust: None,
};
pub(super) static PARTY: Window = Window {
    width: 420.,
    footer: &[],
    model: party,
    build: build_party,
    adjust: None,
};
// Field numbers of the private and the public channels.
const CHANNEL: usize = 0;
const NAME: usize = 1;
const PRIVATE_MESSAGE: usize = 2;
const PUBLIC_MESSAGE: usize = 1;
/// The lines a window lays out; the console keeps the whole history.
const LINES: usize = 40;

/// The newest lines, without the answer that the session puts below them.
fn newest(lines: &str, answer: Option<&str>) -> String {
    let lines = lines.trim_end();
    let lines = answer
        .and_then(|answer| lines.strip_suffix(answer.trim_end()))
        .unwrap_or(lines);
    let lines: Vec<&str> = lines.trim_end().lines().collect();
    lines[lines.len().saturating_sub(LINES)..].join("\n")
}

fn private(link: &PlayLink, view: &FormView, _: &Held) -> Model {
    let panel = link.chat_private_panel();
    let feedback = panel
        .feedback
        .as_deref()
        .filter(|_| panel.presentation.feedback);
    let mut channels = Vec::new();
    if let Some(list) = &panel.list {
        if let Some(id) = list.own_channel {
            channels.push((id, lfmt!("Own channel: {id}", id = id)));
        }
        for invite in &list.invited {
            let (owner, id) = (&invite.owner_name, invite.channel_id);
            channels.push((id, lfmt!("Invitation: {} ({})", owner, id)));
        }
    }
    let channels = channels.into_iter().map(|(id, name)| Row {
        key: id.to_string(),
        values: vec![(CHANNEL, id.to_string())],
        cells: vec![name],
        chosen: panel.channel == Some(id),
        ..default()
    });
    // The session writes the lines of the channel below its number.
    let lines = panel.channel.map_or("", |id| {
        let selected = lfmt!("Selected channel: {id}", id = id);
        view.text
            .split_once(&selected)
            .map_or("", |(_, lines)| lines.trim_start())
    });
    Model {
        status: feedback.unwrap_or_default().into(),
        texts: vec![newest(lines, feedback)],
        lists: vec![channels.collect()],
        ..default()
    }
}

/// Two columns beside each other that end at the same height.
fn columns(body: &mut Body, page: Entity) -> Entity {
    let columns = body.row(page, 5.);
    body.commands
        .entity(columns)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.align_items = AlignItems::Stretch;
            node.flex_wrap = FlexWrap::NoWrap;
        });
    columns
}

/// The lines of a channel; the newest stays at the bottom, and older ones leave at the top.
fn log(body: &mut Body, parent: Entity, height: f32) {
    let place = body.node(
        parent,
        sheet::styled(
            "channels.log",
            Node {
                width: percent(100.),
                height: px(height),
                flex_shrink: 0.,
                overflow: Overflow::clip(),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::End,
                ..default()
            },
        ),
    );
    let lines = body.live(place, 0);
    body.commands.entity(lines).try_insert(sheet::styled(
        "channels.log.lines",
        Node {
            width: percent(100.),
            flex_shrink: 0.,
            ..default()
        },
    ));
}

fn build_private(body: &mut Body, page: Entity) {
    let columns = columns(body, page);
    let channels = body.panel(columns, 210., tr!("Channels"));
    let rows = Rows {
        list: 0,
        columns: &[0.],
        icon: 0.,
    };
    body.list(channels, 114., Cells::Rows(16.), rows);
    let line = body.row(channels, 5.);
    body.button(line, Some(2));
    if let Some(leave) = body.button(line, Some(3)) {
        let closes = local(
            "Leaving your own channel closes it",
            "Opuszczenie własnego kanału zamyka go",
        );
        body.hover(leave, closes);
    }
    let line = body.row(channels, 5.);
    for action in [0, 1] {
        body.button(line, Some(action));
    }
    let lines = body.panel(columns, 0., "");
    log(body, lines, 190.);
    let line = body.row(page, 5.);
    body.label(line, local("Message", "Wiadomość"));
    body.field(line, PRIVATE_MESSAGE, px(330.));
    body.button(line, Some(6));
    let own = body.panel(page, 0., "");
    body.label(
        own,
        local(
            "Invites and exclusions apply to your own channel.",
            "Zaproszenia i wykluczenia dotyczą twojego kanału.",
        ),
    );
    let line = body.row(own, 5.);
    body.label(line, local("Player name", "Nazwa gracza"));
    body.field(line, NAME, px(150.));
    for action in [4, 5] {
        body.button(line, Some(action));
    }
    body.status(page, 28.);
}

fn public(link: &PlayLink, view: &FormView, _: &Held) -> Model {
    let panel = link.chat_public_panel();
    let feedback = panel
        .feedback
        .as_deref()
        .filter(|_| panel.console.presentation.feedback);
    let rooms = ChatRoom::ALL.iter().enumerate().map(|(at, room)| {
        let open = panel.rooms.contains(*room);
        let number = (at + 1).to_string();
        Row {
            key: number.clone(),
            values: vec![(CHANNEL, number)],
            cells: vec![
                room_name(*room).into(),
                if open { tr!("open") } else { tr!("closed") }.into(),
            ],
            chosen: panel.room == *room,
            ..default()
        }
    });
    // Above the lines are a caption and the rooms, below them an empty line and the rooms.
    let lines: Vec<&str> = view.text.lines().collect();
    let around = ChatRoom::ALL.len() + 1;
    let lines = lines
        .get(around..lines.len().saturating_sub(around))
        .map_or_else(String::new, |lines| lines.join("\n"));
    Model {
        status: feedback.unwrap_or_default().into(),
        texts: vec![newest(&lines, feedback)],
        lists: vec![rooms.collect()],
        ..default()
    }
}

fn build_public(body: &mut Body, page: Entity) {
    let columns = columns(body, page);
    let rooms = body.panel(columns, 210., tr!("Channels"));
    let rows = Rows {
        list: 0,
        columns: &[0., 56.],
        icon: 0.,
    };
    body.list(rooms, 130., Cells::Rows(16.), rows);
    let line = body.row(rooms, 5.);
    for action in [0, 1] {
        body.button(line, Some(action));
    }
    let lines = body.panel(columns, 0., "");
    log(body, lines, 180.);
    let line = body.row(page, 5.);
    body.label(line, local("Message", "Wiadomość"));
    body.field(line, PUBLIC_MESSAGE, px(330.));
    body.button(line, Some(2));
    let spells = body.row(page, 5.);
    body.label(spells, local("Movement spells:", "Czary ruchu:"));
    for action in [3, 4, 5] {
        body.button(spells, Some(action));
    }
    body.status(page, 28.);
}

fn party(link: &PlayLink, view: &FormView, _: &Held) -> Model {
    let panel = link.chat_party_room_panel();
    if !panel.selected {
        return Model {
            status: view.text.clone(),
            ..default()
        };
    }
    let feedback = panel.feedback.as_deref();
    // The session's text starts with a caption of its own.
    let lines = view.text.split_once("\r\n").map_or("", |(_, lines)| lines);
    Model {
        status: feedback.unwrap_or_default().into(),
        texts: vec![newest(lines, feedback)],
        ..default()
    }
}

fn build_party(body: &mut Body, page: Entity) {
    let lines = body.panel(page, 0., "");
    log(body, lines, 170.);
    let line = body.row(page, 5.);
    body.field(line, 0, px(310.));
    body.button(line, Some(0));
    body.status(page, 28.);
}

#[cfg(test)]
mod tests {
    use super::newest;

    #[test]
    fn the_newest_lines_stay_and_the_answer_goes_to_its_own_place() {
        assert_eq!(newest("A: hi\r\nB: yo\nno\n", Some("no")), "A: hi\nB: yo");
        assert_eq!(newest("no\n", Some("no")), "");
        assert_eq!(newest("A: no\n", None), "A: no");
        let long: Vec<String> = (0..50).map(|line| line.to_string()).collect();
        let shown = newest(&long.join("\n"), None);
        assert_eq!(shown.lines().next(), Some("10"));
        assert_eq!(shown.lines().last(), Some("49"));
    }
}
