//! An edited section `icons` of `ui.json` on the running client.
use super::{
    ArtFallback, ArtSlot,
    local_icons::{Base, Icons, MapStrips},
};
use crate::bevy_shell::{
    local_art::{LocalArt, icons::Map, skin},
    ui::live_file::Inbox,
};
use bevy::prelude::*;
use std::collections::HashSet;
#[cfg(test)]
mod tests;

#[cfg(feature = "live-ui")]
pub(super) fn watch(app: &mut App) {
    use crate::bevy_shell::{
        local_art::icons,
        ui::{live_file, one_file::Section},
    };
    let source = live_file::source(Section::Icons);
    live_file::watch(app, "live-icons", source, icons::read);
    app.add_systems(PreUpdate, receive.run_if(resource_exists::<Inbox<Map>>));
}

type Shown<'w, 's> = Query<
    'w,
    's,
    (
        &'static mut ArtSlot,
        &'static mut ImageNode,
        Option<&'static Children>,
    ),
>;

/// Each picture changes in the handle that it has, so what draws it follows by itself. A slot
/// whose picture is gone starts again with its built-in look.
fn receive(
    mut commands: Commands,
    inbox: Res<Inbox<Map>>,
    (local, images): (Option<ResMut<LocalArt>>, Option<ResMut<Assets<Image>>>),
    (base, icons): (Option<Res<Base>>, Option<Res<Icons>>),
    mut slots: Shown,
    mut captions: Query<&mut Node, With<ArtFallback>>,
) {
    let (Some(mut local), Some(mut images), Some(base)) = (local, images, base) else {
        return;
    };
    let Some(map) = inbox.take() else { return };
    if !local.change(&mut images, map) {
        return;
    }
    skin::remake(&mut local, &mut images);
    let (next, strips) = base.with_own(&mut local, &mut images);
    let kept: HashSet<_> = next.0.values().map(|(picture, _)| picture.id()).collect();
    let gone: HashSet<_> = icons
        .iter()
        .flat_map(|icons| icons.0.values())
        .map(|(picture, _)| picture.id())
        .filter(|picture| !kept.contains(picture))
        .collect();
    for (mut slot, mut image, children) in &mut slots {
        if !gone.contains(&image.image.id()) {
            continue;
        }
        let key = slot.key.clone();
        slot.show(&key);
        *image = ImageNode {
            color: Color::NONE,
            ..default()
        };
        for child in children.into_iter().flatten() {
            if let Ok(mut caption) = captions.get_mut(*child) {
                caption.display = Display::Flex;
            }
        }
    }
    commands.insert_resource(next);
    if strips.time.is_some() || strips.floors.is_some() {
        commands.insert_resource(strips);
    } else {
        commands.remove_resource::<MapStrips>();
    }
}
