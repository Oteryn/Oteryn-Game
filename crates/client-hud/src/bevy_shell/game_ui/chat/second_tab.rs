//! The place of the second pane's channel at the right end of the tab row: an empty tab with a
//! small picture, or a lit one with the name of the channel.
use super::widgets::{self, ChatLink, TAB_HEIGHT, TAB_WIDTH};
use super::*;
use crate::bevy_shell::{game_ui::art, local_art::skin::ButtonColor};

#[derive(Component)]
pub(super) struct SecondTab {
    icon: Entity,
}

pub(super) fn spawn(commands: &mut Commands, skins: &Skins) -> Entity {
    let link = Action::Link(ChatLink::Split);
    let tab = widgets::button(commands, skins, "", TAB_WIDTH, link, 0);
    let icon = art::spawn(
        commands,
        &skins.font,
        "chat-split",
        "||",
        Vec2::new(34., 8.),
    );
    commands
        .entity(icon)
        .try_insert(Pickable::IGNORE)
        .entry::<Node>()
        .and_modify(|mut node| node.position_type = PositionType::Absolute);
    commands
        .entity(tab)
        .try_insert((
            Name::new("chat.split"),
            SecondTab { icon },
            ChatLink::Split,
            widgets::fixed(Vec2::new(TAB_WIDTH, TAB_HEIGHT)),
            ButtonColor::Tab,
            crate::bevy_shell::hints::Hint(oteryn_client_ui::tr!("Second chat pane").into()),
        ))
        .add_child(icon);
    tab
}

pub(super) fn update(
    state: Res<ChatState>,
    tabs: Query<(Entity, &SecondTab, &Children, Has<bevy::ui::Checked>)>,
    mut icons: Query<&mut Visibility>,
    mut captions: Query<&mut Text>,
    mut commands: Commands,
) {
    let name = state.second.as_deref();
    for (entity, tab, children, lit) in &tabs {
        match (name.is_some(), lit) {
            (true, false) => {
                commands.entity(entity).try_insert(bevy::ui::Checked);
            }
            (false, true) => {
                commands.entity(entity).remove::<bevy::ui::Checked>();
            }
            _ => {}
        }
        if let Ok(mut shown) = icons.get_mut(tab.icon) {
            shown.set_if_neq(if name.is_some() {
                Visibility::Hidden
            } else {
                Visibility::Inherited
            });
        }
        for child in children {
            if let Ok(mut text) = captions.get_mut(*child)
                && text.0 != name.unwrap_or_default()
            {
                text.0 = name.unwrap_or_default().into();
            }
        }
    }
}
