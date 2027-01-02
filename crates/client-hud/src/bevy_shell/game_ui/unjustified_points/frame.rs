//! The frame of the sidebar widget: its title bar, and whether it is folded to that bar.
use super::*;
use crate::bevy_shell::{
    game_ui::{hud_panes::room::DockClose, parts::LocalPicture},
    gameplay_dialogs::popup::context_caption,
    ui::toolbar::shortcut_label,
};

/// The id of the saved shape.
const ID: &str = "unjustified_points";

/// How the character left the widget.
#[derive(Resource, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Shape {
    pub minimised: bool,
}

/// The state of the widget comes back at the character's next login.
pub(super) fn remember(
    owner: NonSend<HostOwner>,
    state: Res<State>,
    roots: Query<Has<tracker::Folded>, With<tracker::Panel>>,
    mut shape: ResMut<Shape>,
    mut read: Local<Option<u64>>,
) {
    if owner.play.is_none() {
        *read = None;
        return;
    }
    let generation = owner.generation();
    if *read != Some(generation) {
        *read = Some(generation);
        *shape = owner.recall(ID).unwrap_or_default();
        return;
    }
    let Some(minimised) = state
        .root
        .filter(|_| state.generation == generation)
        .and_then(|root| roots.get(root).ok())
    else {
        return;
    };
    if shape.minimised != minimised {
        shape.minimised = minimised;
        owner.remember(ID, &*shape);
    }
}

/// The empty widget with its picture, its title and its buttons.
pub(super) fn window(commands: &mut Commands, skins: &Skins, generation: u64) -> Entity {
    let root = commands
        .spawn((
            tracker::panel(skins),
            sheet::named("unjustified_points.window"),
        ))
        .id();
    let bar = tracker::bar(
        commands,
        skins,
        root,
        LocalPicture::whole(
            "images/skin/classic/icon-unjustified-points-widget.png",
            12,
            12,
        ),
        shortcut_label("Unjustified Points"),
    );
    tracker::fold_tool(commands, skins, bar);
    let close = tracker::Tool("widget-close", "×", context_caption("Close", "Zamknij"));
    let close = tracker::tool(
        commands,
        skins,
        bar,
        close,
        (Control(generation), DockClose),
    );
    commands.entity(close).observe(activate);
    root
}
