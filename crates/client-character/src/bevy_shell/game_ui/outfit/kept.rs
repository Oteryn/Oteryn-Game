//! The preview choices and the last preset of a character, back when the window opens again.
use super::*;
use serde::{Deserialize, Serialize};

const NAME: &str = "outfit";

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Kept {
    floor: bool,
    still: bool,
    no_character: bool,
    no_mount: bool,
    bars: bool,
    title: bool,
    preset: Option<String>,
}

pub(super) fn restore(owner: &HostOwner, link: &crate::play::PlayLink, state: &mut State) {
    let Some(kept) = owner.recall::<Kept>(NAME) else {
        return;
    };
    state.playback.moving = !kept.still;
    state.playback.layers.floor = kept.floor;
    state.playback.layers.character = !kept.no_character;
    state.playback.layers.mount = !kept.no_mount;
    state.show_bars = kept.bars;
    state.gallery.title_visible = kept.title;
    if kept.title && link.character_info_panel().own_titles.is_none() {
        link.request_own_character_title();
    }
    if let Some(name) = kept.preset
        && let Some(saved) = owner.settings.preferences.outfit_presets.get(&name)
    {
        let familiars = &owner.settings.preferences.outfit_familiars;
        if presets::apply(link, state, &name, saved) {
            state.want_familiar(familiars.get(&name).map(String::as_str));
        }
    }
}

pub(super) fn remember(
    owner: NonSend<HostOwner>,
    state: Res<State>,
    mut last: Local<Option<(u64, Kept)>>,
) {
    // The window has just closed or belongs to an earlier session: nothing of it is shown.
    let Some((generation, panel)) = &state.rendered else {
        return;
    };
    if *generation != owner.generation() {
        return;
    }
    let layers = &state.playback.layers;
    // As in OTClient, a changed look is no longer the preset: it does not come back over it.
    let presets = &owner.settings.preferences.outfit_presets;
    let kept = Kept {
        floor: layers.floor,
        still: !state.playback.moving,
        no_character: !layers.character,
        no_mount: !layers.mount,
        bars: state.show_bars,
        title: state.gallery.title_visible,
        preset: state.preset.clone().filter(|name| {
            presets
                .get(name)
                .is_some_and(|saved| presets::shown(&state, &panel.fields, saved))
                && !owner
                    .settings
                    .preferences
                    .outfit_familiars
                    .get(name)
                    .is_some_and(|key| state.familiar.left(key))
        }),
    };
    let now = (*generation, kept);
    if last.as_ref() != Some(&now) {
        owner.remember(NAME, &now.1);
        *last = Some(now);
    }
}
