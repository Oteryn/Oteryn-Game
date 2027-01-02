//! The character's own cast: its settings with the consent to be shown, and its chat with the
//! viewers.
use super::*;

pub(super) static SETTINGS: Window = Window {
    width: 430.,
    footer: &[],
    model: settings,
    build: build_settings,
    adjust: None,
};
pub(super) static CHAT: Window = Window {
    width: 520.,
    footer: &[],
    model: chat,
    build: build_chat,
    adjust: None,
};
// Field numbers of the settings.
const DELAY: usize = 0;
const VIEWERS: usize = 1;
const PASSWORD: usize = 2;
const ACCESS: usize = 3;
/// The delays, in seconds, that a small button sets.
const DELAYS: [&str; 4] = ["0", "30", "60", "300"];
// Field numbers of the chat.
const REPLY: usize = 0;
const VIEWER: usize = 1;

fn settings(link: &PlayLink, view: &FormView, held: &Held) -> Model {
    let panel = link.cast_control_panel();
    let password = held.value(view, PASSWORD) == "1";
    let mut choices: Vec<(usize, String)> = DELAYS
        .iter()
        .map(|delay| (DELAY, (*delay).into()))
        .collect();
    choices.push((PASSWORD, if password { "0" } else { "1" }.into()));
    Model {
        status: view.text.clone(),
        marks: vec![
            password,
            panel.consent_known && panel.allow_shown,
            panel.consent_known && !panel.allow_shown,
        ],
        choices,
        limits: [1, 50],
        ..default()
    }
}

fn build_settings(body: &mut Body, page: Entity) {
    let own = body.panel(page, 0., "");
    let line = body.row(own, 5.);
    body.label(line, tr!("Delay seconds (0–300)"));
    body.field(line, DELAY, px(44.));
    for (choice, delay) in DELAYS.into_iter().enumerate() {
        body.choice(line, &format!("{delay} s"), choice);
    }
    let line = body.row(own, 5.);
    body.label(line, tr!("Viewer limit (1–50)"));
    body.field(line, VIEWERS, px(44.));
    body.steps(line, VIEWERS);
    let password = local(
        "Viewers need the password from the account settings",
        "Widzowie podają hasło z ustawień konta",
    );
    body.check_choice(own, password, DELAYS.len(), 0, false);
    let line = body.row(own, 5.);
    body.label(line, tr!("Saved access revision"));
    let access = body.field(line, ACCESS, px(80.));
    body.hover(
        access,
        local(
            "The number the account settings show for the saved cast access",
            "Numer, który ustawienia konta pokazują przy zapisanym dostępie do transmisji",
        ),
    );
    let line = body.row(own, 5.);
    for action in [0, 1, 5] {
        body.button(line, Some(action));
    }
    let shown = local(
        "This character in the casts of others",
        "Ta postać w transmisjach innych",
    );
    let consent = body.panel(page, 0., shown);
    let line = body.row(consent, 10.);
    body.check(line, 3, 1, true);
    body.check(line, 4, 2, true);
    body.button(line, Some(2));
    body.status(page, 91.);
}

fn chat(link: &PlayLink, _: &FormView, _: &Held) -> Model {
    let panel = link.cast_chat_panel();
    let word = local("Viewer", "Widz");
    // The server names a viewer by a long number; the place in the list tells them apart.
    let name = |handle: &[u8; 16]| {
        let at = panel.subjects.iter().position(|known| known == handle);
        at.map_or_else(|| word.to_owned(), |at| format!("{word} {}", at + 1))
    };
    let viewers = panel.subjects.iter().map(|handle| {
        let key: String = handle.iter().map(|byte| format!("{byte:02x}")).collect();
        let last = panel.lines.iter().rev().find(|line| line.handle == *handle);
        let last = last.map_or("", |line| parted(&line.text).1);
        Row {
            values: vec![(VIEWER, key.clone())],
            key,
            cells: vec![name(handle), last.into()],
            ..default()
        }
    });
    let old = panel.lines.len().saturating_sub(12);
    let lines = panel.lines.iter().skip(old).map(|line| {
        let (speaker, text) = parted(&line.text);
        if speaker.starts_with("Viewer-") {
            format!("{}: {text}", name(&line.handle))
        } else {
            line.text.clone()
        }
    });
    Model {
        status: lines.collect::<Vec<_>>().join("\n"),
        texts: vec![
            lfmt!("Viewers: {}", panel.subjects.len()),
            panel.feedback.clone(),
        ],
        lists: vec![viewers.collect()],
        ..default()
    }
}

/// The speaker, whom the server puts before the text of a line, and the text.
fn parted(line: &str) -> (&str, &str) {
    line.split_once(": ").unwrap_or(("", line))
}

fn build_chat(body: &mut Body, page: Entity) {
    body.label(
        page,
        local(
            "Viewers receive their copies after the cast delay.",
            "Widzowie dostają wiadomości z opóźnieniem transmisji.",
        ),
    );
    let columns = body.row(page, 5.);
    body.commands
        .entity(columns)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.align_items = AlignItems::Stretch;
            node.flex_wrap = FlexWrap::NoWrap;
        });
    let viewers = body.panel(columns, 220., "");
    body.live(viewers, 0);
    let rows = Rows {
        list: 0,
        columns: &[62., 0.],
        icon: 0.,
    };
    body.list(viewers, 146., Cells::Rows(16.), rows);
    let lines = body.panel(columns, 0., "");
    body.status(lines, 166.);
    let chosen = body.row(page, 5.);
    body.label(chosen, local("Chosen viewer:", "Wybrany widz:"));
    for action in [1, 2, 3, 4] {
        body.button(chosen, Some(action));
    }
    let reply = body.row(page, 5.);
    body.field(reply, REPLY, px(370.));
    body.button(reply, Some(0));
    body.live(page, 1);
}
