//! The account's main character, its friends by group, and who may see the main character.
use super::*;
use serde_json::Value;

pub(super) static WINDOW: Window = Window {
    width: 650.,
    footer: &[0],
    model,
    build,
    adjust: Some(adjust),
};
// Field numbers of the form. The third holds a friend's new group for one button and the groups
// that see the main character for another, so the window keeps the friend's group on its own.
const NAME: usize = 0;
const HANDLE: usize = 1;
const SHARES: usize = 2;
const GROUP: usize = 3;
const SET_GROUP: usize = 7;
const COLUMNS: &[f32] = &[0., 120., 100., 180.];

fn groups() -> [&'static str; 3] {
    [
        local("Close Friends", "Bliscy znajomi"),
        local("Friends", "Znajomi"),
        local("Contacts", "Kontakty"),
    ]
}

fn group_name(number: u64) -> String {
    usize::try_from(number)
        .ok()
        .and_then(|number| groups().get(number.checked_sub(1)?).copied())
        .unwrap_or_default()
        .into()
}

fn row(value: &Value, chosen: &str) -> Row {
    let handle = value["handle"].to_string();
    let state = value["state"].as_str().unwrap_or_default();
    let friend = state == "friend";
    let group = value["group"].as_u64().filter(|_| friend);
    let state = match state {
        "friend" => local("Friend", "Znajomy"),
        "incoming" => local("Invites you", "Zaprasza cię"),
        "outgoing" => local("Invited", "Zaproszony"),
        _ => "",
    };
    let mut values = vec![(HANDLE, handle.clone())];
    values.extend(group.map(|group| (GROUP, group.to_string())));
    Row {
        chosen: handle == chosen,
        key: handle,
        values,
        cells: vec![
            value["name"].as_str().unwrap_or_default().into(),
            state.into(),
            group.map_or_else(|| "-".into(), group_name),
            value["main_character"]
                .as_str()
                .unwrap_or(local("not shared", "nieudostępniona"))
                .into(),
        ],
        ..default()
    }
}

/// The numbers of a list such as `1,3` that name a group.
fn numbers(text: &str) -> [bool; 3] {
    std::array::from_fn(|at| {
        text.split(',')
            .any(|part| part.trim().parse::<usize>() == Ok(at + 1))
    })
}

fn joined(shown: [bool; 3]) -> String {
    let numbers: Vec<String> = (1..)
        .zip(shown)
        .filter(|(_, shown): &(u8, bool)| *shown)
        .map(|(number, _)| number.to_string())
        .collect();
    numbers.join(",")
}

fn model(link: &PlayLink, view: &FormView, held: &Held) -> Model {
    let panel = link.vip_panel();
    let account = panel
        .account_view
        .as_deref()
        .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
        .unwrap_or_default();
    let mut status = local(
        "Accepting can share your main character according to your disclosure settings.",
        "Przyjęcie może pokazać twoją główną postać zgodnie z ustawieniami poniżej.",
    )
    .to_owned();
    if let Some(feedback) = &panel.feedback {
        status.push('\n');
        status.push_str(feedback);
    }
    let main = account["main_character"]
        .as_str()
        .unwrap_or(local("not selected", "nie wybrano"));
    let mut texts = vec![format!(
        "{}: {main}",
        local("My main character", "Moja główna postać")
    )];
    let kept: Vec<String> = account["share_groups"]
        .as_array()
        .into_iter()
        .flatten()
        .map(Value::to_string)
        .collect();
    let kept = numbers(&kept.join(","));
    texts.push(account["public_main"].as_bool().map_or_else(
        || {
            if account.is_null() {
                return String::new();
            }
            local(
                "This server has no settings for the main character",
                "Ten serwer nie ma ustawień głównej postaci",
            )
            .into()
        },
        |public| {
            let named: Vec<&str> = groups()
                .into_iter()
                .zip(kept)
                .filter_map(|(name, shown)| shown.then_some(name))
                .collect();
            let shown = if public {
                local("everyone", "wszyscy").to_owned()
            } else if named.is_empty() {
                local("nobody", "nikt").to_owned()
            } else {
                named.join(", ")
            };
            let label = local("Main character shown to", "Główną postać widzą");
            format!("{label}: {shown}")
        },
    ));

    let chosen = view.fields.get(HANDLE).map_or("", |handle| handle.trim());
    let rows: Vec<Row> = account["account_friends"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|friend| row(friend, chosen))
        .collect();
    let group = held.drafts.get(&GROUP).cloned().or_else(|| {
        let (_, row) = held.row(0, &rows)?;
        let (_, group) = row.values.iter().find(|(field, _)| *field == GROUP)?;
        Some(group.clone())
    });
    let shares = held.drafts.get(&SHARES).map_or(kept, |text| numbers(text));
    let mut marks: Vec<bool> = ["1", "2", "3"]
        .into_iter()
        .map(|number| group.as_deref() == Some(number))
        .collect();
    marks.extend(shares);
    let mut choices: Vec<(usize, String)> = ["1", "2", "3"]
        .into_iter()
        .map(|number| (GROUP, number.into()))
        .collect();
    choices.extend((0..3).map(|at| {
        let mut next = shares;
        next[at] = !next[at];
        (SHARES, joined(next))
    }));
    Model {
        status,
        texts,
        marks,
        lists: vec![rows],
        values: vec![(SHARES, joined(kept))],
        choices,
        ..default()
    }
}

fn adjust(action: usize, values: &mut Values) {
    let group = values.remove(&GROUP).unwrap_or_default();
    if action == SET_GROUP {
        values.insert(SHARES, group);
    }
}

/// Both rows of choices read the same, so each choice has a name.
fn named(body: &mut Body, part: Entity, kind: &str, at: usize) {
    let name = Name::new(format!("friends.{kind}.{}", at + 1));
    body.commands.entity(part).try_insert(name);
}

fn build(body: &mut Body, page: Entity) {
    let main = body.row(page, 10.);
    body.live(main, 0);
    body.button(main, Some(1));

    let friends = body.panel(page, 0., "");
    let header = body.row(friends, 6.);
    body.commands
        .entity(header)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.flex_wrap = FlexWrap::NoWrap;
            node.padding = px(4.).horizontal();
        });
    let titles = [
        local("Name", "Imię"),
        local("Status", "Stan"),
        local("Group", "Grupa"),
        local("Main character", "Główna postać"),
    ];
    for (title, width) in titles.into_iter().zip(COLUMNS) {
        let cell = body.column(header, *width, 0.);
        body.label(cell, title);
    }
    let rows = Rows {
        list: 0,
        columns: COLUMNS,
        icon: 0.,
    };
    body.list(friends, 128., Cells::Rows(16.), rows);
    let answer = body.row(friends, 5.);
    for action in [3, 5, 4, 6] {
        body.button(answer, Some(action));
    }
    let group = body.row(friends, 10.);
    body.label(group, local("Group of the friend:", "Grupa znajomego:"));
    for (at, name) in groups().into_iter().enumerate() {
        let part = body.check_choice(group, name, at, at, true);
        named(body, part, "group", at);
    }
    body.button(group, Some(SET_GROUP));

    let shares = body.panel(page, 0., "");
    body.live(shares, 1);
    let line = body.row(shares, 10.);
    for (at, name) in groups().into_iter().enumerate() {
        let part = body.check_choice(line, name, 3 + at, 3 + at, false);
        named(body, part, "share", at);
    }
    body.button(line, Some(8));
    body.button(line, Some(9));

    let others = body.panel(page, 0., "");
    let line = body.row(others, 5.);
    let name = body.field(line, NAME, px(150.));
    body.hover(
        name,
        local(
            "Name of a character of the other account",
            "Imię postaci z drugiego konta",
        ),
    );
    for action in [2, 10, 11, 12] {
        body.button(line, Some(action));
    }
    body.status(page, 44.);
}

#[cfg(test)]
#[test]
fn a_group_choice_goes_only_to_its_own_button() {
    let drafts = || Values::from([(GROUP, "1".to_owned()), (SHARES, "2,3".to_owned())]);
    for (action, wanted) in [(SET_GROUP, "1"), (8, "2,3")] {
        let mut values = drafts();
        adjust(action, &mut values);
        assert_eq!(values, Values::from([(SHARES, wanted.to_owned())]));
    }
    assert_eq!(joined(numbers("1, 3")), "1,3");
}
