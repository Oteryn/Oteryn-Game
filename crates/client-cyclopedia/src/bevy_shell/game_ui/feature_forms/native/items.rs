//! Writing and posting an item, training with one, and the time left on one. The items are picked
//! by name from what the character carries and from the objects around the character.
use super::*;
use crate::bevy_shell::game_ui::shared::carried_items;
use bevy::text::{LineBreak, TextReadWriteMode};
use oteryn_session::ItemEntry;
use std::collections::{BTreeMap, BTreeSet};

pub mod skill_bars;

pub(super) static MAIL: Window = Window {
    width: 520.,
    footer: &[0, 1],
    model: mail,
    build: build_mail,
    adjust: None,
};
pub(super) static TRAINING: Window = Window {
    width: 540.,
    footer: &[],
    model: training,
    build: build_training,
    adjust: None,
};
pub(super) static TIMED: Window = Window {
    width: 400.,
    footer: &[0, 1, 2],
    model: timed,
    build: |body, page| {
        body.label(page, local("Carried items", "Noszone przedmioty"));
        body.list(page, 182., Cells::Rows(36.), rows(0));
        body.status(page, 78.);
    },
    adjust: None,
};
/// Names are asked of the server one at a time, so only the nearest objects get one.
const NAMED_OBJECTS: usize = 24;

fn rows(list: usize) -> Rows {
    Rows {
        list,
        columns: &[0., 80.],
        icon: 32.,
    }
}

/// The session's answer without the window's name in its first line.
fn answer(text: &str) -> String {
    let lines = text.lines().skip(1).filter(|line| !line.trim().is_empty());
    lines.collect::<Vec<_>>().join("\n")
}

/// The items a window offers, each once, and their names.
struct Offered {
    carried: Vec<ItemEntry>,
    around: Vec<(ItemEntry, u32)>,
    names: BTreeMap<u32, String>,
}

impl Offered {
    pub fn new(link: &PlayLink, held: &Held, objects: bool) -> Self {
        let mut seen = BTreeSet::new();
        let mut carried = carried_items(link);
        carried.retain(|item| seen.insert(item.handle));
        let mut around = if objects {
            held.around.clone()
        } else {
            Vec::new()
        };
        around.retain(|(item, _)| seen.insert(item.handle));
        let near = around.iter().take(NAMED_OBJECTS).map(|(item, _)| item);
        let mut wanted: Vec<u32> = carried
            .iter()
            .chain(near)
            .map(|item| item.item_definition_ref.get())
            .collect();
        let mut asked = BTreeSet::new();
        wanted.retain(|definition| asked.insert(*definition));
        Self {
            names: link.item_names(&wanted),
            carried,
            around,
        }
    }

    fn row(&self, item: &ItemEntry, note: String, field: usize, current: &str) -> Row {
        let handle = item.handle.get().to_string();
        let definition = item.item_definition_ref.get();
        let mut name = self
            .names
            .get(&definition)
            .cloned()
            .unwrap_or_else(|| lfmt!("Item {definition}", definition = definition));
        if item.count.get() > 1 {
            name = format!("{name} ({})", item.count);
        }
        Row {
            chosen: handle == current.trim(),
            values: vec![(field, handle.clone())],
            key: handle,
            picture: Some(if item.appearance_id == 0 {
                Picture::Unknown
            } else {
                Picture::Item {
                    appearance: item.appearance_id,
                    count: item.count.get(),
                }
            }),
            cells: vec![name, note],
            ..default()
        }
    }

    fn carried(&self, field: usize, current: &str) -> Vec<Row> {
        let rows = self.carried.iter();
        rows.map(|item| self.row(item, String::new(), field, current))
            .collect()
    }

    /// The objects in view, the nearest first.
    fn around(&self, field: usize, current: &str) -> Vec<Row> {
        let rows = self.around.iter().map(|(item, distance)| {
            let distance = format!("{}: {distance}", local("Distance", "Odległość"));
            self.row(item, distance, field, current)
        });
        rows.collect()
    }
}

/// Keeps an item in the list that came from its own menu and is not among the offered ones.
pub fn with_chosen(mut rows: Vec<Row>, field: usize, current: &str) -> Vec<Row> {
    let current = current.trim();
    if !current.is_empty() && !rows.iter().any(|row| row.chosen) {
        rows.insert(
            0,
            Row {
                key: current.into(),
                values: vec![(field, current.into())],
                picture: Some(Picture::Unknown),
                cells: vec![
                    local("The item chosen before", "Wcześniej wybrany przedmiot").into(),
                    String::new(),
                ],
                chosen: true,
                ..default()
            },
        );
    }
    rows
}

fn mail(link: &PlayLink, view: &FormView, held: &Held) -> Model {
    let [item, mailbox, _] = link.mail_panel().fields;
    let offered = Offered::new(link, held, true);
    let mut items = offered.carried(0, &item);
    items.extend(offered.around(0, &item));
    Model {
        status: answer(&view.text),
        lists: vec![
            with_chosen(items, 0, &item),
            with_chosen(offered.around(1, &mailbox), 1, &mailbox),
        ],
        ..default()
    }
}

fn training(link: &PlayLink, view: &FormView, held: &Held) -> Model {
    let [statue, weapon, dummy] = link.training_panel().fields;
    let offered = Offered::new(link, held, true);
    Model {
        status: answer(&view.text),
        lists: vec![
            with_chosen(offered.around(0, &statue), 0, &statue),
            with_chosen(offered.carried(1, &weapon), 1, &weapon),
            with_chosen(offered.around(2, &dummy), 2, &dummy),
        ],
        ..default()
    }
}

fn timed(link: &PlayLink, view: &FormView, held: &Held) -> Model {
    let panel = link.timed_item_panel();
    let [item, _] = &panel.fields;
    let offered = Offered::new(link, held, false);
    let mut items = with_chosen(offered.carried(0, item), 0, item);
    for row in items.iter_mut().filter(|row| !row.chosen) {
        // The session knows the revision of its own item only; another one is inspected first.
        row.values.push((1, "0".into()));
    }
    let mut text = answer(&view.text.replacen(&panel.summary, "", 1));
    for item in &offered.carried {
        text = text.replace(
            &format!("Choose Timed item on item {}.", item.handle),
            local(
                "Pick the first of them in the list and press Inspect.",
                "Wybierz pierwszą z nich na liście i naciśnij Sprawdź.",
            ),
        );
    }
    let details = details(&panel.summary);
    Model {
        status: format!("{details}\n{text}").trim().into(),
        lists: vec![items],
        ..default()
    }
}

/// The server's facts about the item, without its revision and the facts it has none of.
pub fn details(summary: &str) -> String {
    let parts: Vec<&str> = summary.split(['|', '\n']).map(str::trim).collect();
    let [_, charges, time, retired, fee] = parts[..] else {
        return summary.into();
    };
    let given = |part: &str| {
        let value = part.split_once("Some(")?.1.split(')').next()?;
        value.parse::<u64>().ok()
    };
    let mut lines = Vec::new();
    if let Some(charges) = given(charges) {
        lines.push(format!("{}: {charges}", local("Charges", "Ładunki")));
    }
    if let Some(left) = given(time) {
        let seconds = left / 1000;
        let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
        lines.push(format!(
            "{}: {}",
            local("Time left", "Pozostały czas"),
            if hours > 0 {
                format!("{hours}h {minutes}min")
            } else {
                format!("{minutes}min {}s", seconds % 60)
            }
        ));
    }
    if retired.ends_with("true") {
        lines.push(local("This item is used up.", "Ten przedmiot jest zużyty.").into());
    }
    if fee.contains(|letter: char| ('1'..='9').contains(&letter)) {
        lines.push(fee.into());
    }
    lines.join("\n")
}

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

/// The text of the letter: it takes keys only while no request of the window waits, as
/// OTClient opens its text window only with the text that the server sent.
#[derive(Component)]
pub(in super::super) struct LetterText;

fn build_mail(body: &mut Body, page: Entity) {
    let lists = columns(body, page);
    let items = body.panel(lists, 240., tr!("Selected item"));
    body.list(items, 146., Cells::Rows(36.), rows(0));
    let mailboxes = body.panel(lists, 0., tr!("Selected mailbox (for posting)"));
    body.list(mailboxes, 146., Cells::Rows(36.), rows(1));
    body.label(page, tr!("Text (include recipient address for mail)"));
    let letter = body.field(page, 2, percent(100.));
    let mut letter = body.commands.entity(letter);
    letter
        .try_insert(TextLayout::linebreak(LineBreak::WordOrCharacter))
        .entry::<EditableText>()
        .and_modify(|mut text| {
            text.allow_newlines = true;
            text.visible_lines = Some(6.);
        });
    // The item's text is still on its way and would replace what the player types.
    letter.try_insert(LetterText);
    if body.target.pending {
        // The keyboard of Bevy asks only the mode of a field, not whether it is disabled.
        letter.try_insert((InteractionDisabled, TextReadWriteMode::ReadOnly));
    }
    letter.entry::<Node>().and_modify(|mut node| {
        node.height = px(104.);
        node.overflow = Overflow::clip();
    });
    body.status(page, 64.);
}

fn build_training(body: &mut Body, page: Entity) {
    let layout = body.layout;
    let exercise = columns(body, page);
    let weapons = body.panel(exercise, 250., local("Exercise weapon", "Broń treningowa"));
    body.list(weapons, 110., Cells::Rows(36.), rows(1));
    let dummies = body.panel(
        exercise,
        0.,
        local("Exercise dummy nearby", "Manekin treningowy w pobliżu"),
    );
    body.list(dummies, 110., Cells::Rows(36.), rows(2));
    let start = body.row(page, 5.);
    // The session that lets the player choose the skill needs no statue.
    let choice = layout.buttons.contains(&"Compare skills");
    let offline = columns(body, page);
    if !choice {
        let statues = body.panel(
            offline,
            250.,
            local(
                "Offline training statue nearby",
                "Posąg treningu offline w pobliżu",
            ),
        );
        body.list(statues, 110., Cells::Rows(36.), rows(0));
    }
    let skills = body.panel(offline, 0., tr!("Offline training"));
    if choice {
        body.label(skills, local(
            "While logged out, you can train one of these skills using offline training. Shielding is always trained alongside.",
            "Po wylogowaniu możesz trenować jedną z tych umiejętności w treningu offline. Obrona trenuje się zawsze razem z nią.",
        ));
    }
    let bars = skill_bars::build(body, skills, if choice { 190. } else { 112. });
    let others = body.row(skills, 5.);
    for (action, label) in layout.buttons.iter().enumerate() {
        let place = match *label {
            "Start" | "Status" | "Stop" => start,
            // The window asks for the skills itself and has a button beside each of them.
            "Offline" | "Compare skills" if choice => continue,
            label => skill_bars::place(&bars, label).unwrap_or(others),
        };
        body.button(place, Some(action));
    }
    body.status(page, 91.);
}
