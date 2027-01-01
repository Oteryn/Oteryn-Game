//! The Outfit Memorial: golden and token outfits, and the talk with the NPC who gives them.
use super::*;
use crate::bevy_shell::ui::sheet;
use oteryn_client_ui::appearance::MemorialPanel;
use parts::LocalPicture;

pub(super) static WINDOW: Window = Window {
    width: 500.,
    footer: &[],
    model,
    build,
    adjust: None,
};
const TABS: [LocalPicture; 2] = [
    LocalPicture::whole("images/skin/classic/icon-goldenoutfit.png", 32, 32),
    LocalPicture::whole("images/skin/classic/icon-crownsetoutfit.png", 32, 32),
];

fn model(link: &PlayLink, view: &FormView, _: &Held) -> Model {
    let panel = link.appearance_panel().memorial;
    Model {
        status: words(&panel, &view.text),
        marks: vec![!panel.tokens, panel.tokens],
        pictures: vec![Picture::Look(panel.look())],
        ..default()
    }
}

/// The session's text; its fixed words in Polish for a Polish player. The names of the outfits
/// and what the NPC says stay as they are.
fn words(panel: &MemorialPanel, text: &str) -> String {
    use oteryn_client_ui::localization::{Language, current};
    const TALK: &str = "Current server conversation:\r\n";
    if current() != Language::Pl {
        return text.into();
    }
    let offer = panel.offer();
    let talk = text.split_once(TALK).map_or("", |(_, talk)| talk);
    format!(
        "{}\n{} | {} | dodatki {} (tylko podgląd)\nNajpierw porozmawiaj w grze z NPC {}.\n{}\nPrzyciski Tak i Nie odpowiadają na bieżące pytanie NPC.\n\nRozmowa:\n{talk}",
        if panel.tokens {
            "Wymiana żetonów"
        } else {
            "Złote stroje"
        },
        offer.label,
        if panel.female {
            "Kobieta"
        } else {
            "Mężczyzna"
        },
        panel.addons,
        offer.npc,
        offer.instructions
    )
}

fn build(body: &mut Body, page: Entity) {
    let tabs = body.row(page, 2.);
    for (action, icon) in TABS.into_iter().enumerate() {
        let Some(tab) = body.button(tabs, Some(action)) else {
            continue;
        };
        body.commands
            .entity(tab)
            .entry::<Node>()
            .and_modify(|mut node| {
                node.height = px(34.);
                node.min_width = px(150.);
                // The icon stands before the caption.
                node.flex_direction = FlexDirection::RowReverse;
            });
        body.on(tab, action);
        parts::icon(body.commands, body.skin, tab, icon, 32.);
    }
    let columns = body.row(page, 5.);
    body.commands
        .entity(columns)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.align_items = AlignItems::Stretch;
            node.flex_wrap = FlexWrap::NoWrap;
        });
    let left = body.panel(columns, 172., "");
    let stage = body.node(
        left,
        sheet::styled(
            "memorial.stage",
            Node {
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
        ),
    );
    body.commands
        .entity(stage)
        .try_insert(source::frame(body.skin.inset.clone(), [1.; 4]));
    body.picture(stage, 0, 96.);
    let turn = body.row(left, 5.);
    for action in [2, 3] {
        body.button(turn, Some(action));
    }
    for action in [4, 5] {
        body.button(left, Some(action));
    }
    let right = body.column(columns, 0., 0.);
    body.status(right, 260.);
    body.rule(page);
    for actions in [6..9, 9..12] {
        let line = body.row(page, 5.);
        for action in actions {
            body.button(line, Some(action));
        }
    }
}
