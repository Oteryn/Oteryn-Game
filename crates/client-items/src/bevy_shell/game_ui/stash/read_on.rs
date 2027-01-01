//! The stash is one list: the next page of the server is read when the player scrolls near the end.
use super::*;

/// The scrolled pictures of the stash.
#[derive(Component)]
pub struct List;

type Areas<'w, 's> =
    Query<'w, 's, (&'static ComputedNode, &'static ScrollPosition), (With<List>, With<Node>)>;

pub fn read_on(
    owner: NonSend<HostOwner>,
    state: Res<State>,
    lists: Areas,
    search: Query<&EditableText, With<Search>>,
    held: Query<(), (With<Control>, With<Pressed>)>,
    guard: ModalGuard,
) {
    let (Some(panel), Some(root)) = (&state.panel, state.root) else {
        return;
    };
    // An answer rebuilds the window, so whatever the player is doing in it comes first.
    if panel.pending
        || !(panel.has_more || panel.stale)
        || state.dirty
        || state.amount.is_some()
        || state.carried_menu.is_some()
        || state.contents.is_some()
        || state.selector.is_some()
        || state.filter.is_some()
        || !held.is_empty()
        || search
            .iter()
            .any(|text| text.value().to_string().trim() != panel.query.trim())
        || !guard.allows(root)
        || !valid(&owner, &state)
    {
        return;
    }
    // Half a window ahead, so the list is there before the player reaches its end.
    let near = lists.iter().any(|(node, scroll)| {
        let shown = node.size().y * node.inverse_scale_factor();
        let all = node.content_size().y * node.inverse_scale_factor();
        shown > 0. && all - shown - scroll.0.y <= shown / 2.
    });
    if (near || panel.stale)
        && let Some(play) = &owner.play
    {
        play.link.stash_read_on(panel);
    }
}
