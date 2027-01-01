//! The gift for a player who comes back after a long time.
use super::*;
use crate::bevy_shell::local_art::skin::ButtonColor;
use crate::bevy_shell::ui::sheet;

pub(super) static WINDOW: Window = Window {
    width: 400.,
    footer: &[0],
    model,
    build,
    adjust: None,
};
/// The gift of `daily_reward/returner.rs`: one health potion.
const POTION: Picture = Picture::Item {
    appearance: 266,
    count: 1,
};

fn model(link: &PlayLink, view: &FormView, _: &Held) -> Model {
    let offered = link.daily_reward_panel().returner.offer.is_some();
    Model {
        // The window asks by itself when it opens.
        status: if view.pending && !offered {
            tr!("Waiting for the server").into()
        } else {
            view.text.clone()
        },
        pictures: vec![if offered { POTION } else { Picture::None }],
        ..default()
    }
}

fn build(body: &mut Body, page: Entity) {
    let line = body.row(page, 10.);
    body.commands
        .entity(line)
        .entry::<Node>()
        .and_modify(|mut node| node.flex_wrap = FlexWrap::NoWrap);
    let slot = body.node(
        line,
        sheet::styled(
            "returner.reward",
            Node {
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
        ),
    );
    body.commands
        .entity(slot)
        .try_insert(source::frame(body.skin.inset.clone(), [1.; 4]));
    body.picture(slot, 0, 64.);
    let answer = body.column(line, 0., 0.);
    body.status(answer, 84.);
    let claim = body.row(page, 5.);
    body.commands
        .entity(claim)
        .entry::<Node>()
        .and_modify(|mut node| node.justify_content = JustifyContent::Center);
    if let Some(button) = body.button(claim, Some(1)) {
        body.commands.entity(button).try_insert(ButtonColor::Green);
    }
}
