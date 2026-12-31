
use super::*;

/// An app that draws the pictures of `root`.
pub(in crate::bevy_shell::game_ui) fn install(app: &mut App, root: &std::path::Path) {
    app.insert_resource(LocalArt::at(root));
    super::super::pictures(app);
}
/// The shown cell of every node that draws `art`; `None` stands for the whole picture.
pub(in crate::bevy_shell::game_ui) fn cells(app: &mut App, art: Art) -> Vec<Option<Rect>> {
    let Some(wanted) = app.world().resource::<LocalArt>().known(art).cloned() else {
        return Vec::new();
    };
    let world = app.world_mut();
    world
        .query::<&ImageNode>()
        .iter(world)
        .filter(|image| image.image == wanted)
        .map(|image| image.rect)
        .collect()
}
/// The rectangle of the cell `index` in a strip of square cells.
pub(in crate::bevy_shell::game_ui) fn cell(index: u32, side: u32) -> Option<Rect> {
    let min = UVec2::new(index * side, 0).as_vec2();
    Some(Rect::from_corners(min, min + Vec2::splat(side as f32)))
}
