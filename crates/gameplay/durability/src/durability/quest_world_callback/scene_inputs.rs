//! Resolve exact deliveries before any input is burned.
use super::{Callback, QuestWorldToolContext};
use oteryn_gameplay_quests::quest::world_callbacks::Offering;

type Selection<'a> = (&'a Offering, Option<&'a [u8]>);

pub(super) fn select<'a>(
    callback: &Callback,
    context: &'a QuestWorldToolContext,
    offerings: Vec<&'a Offering>,
) -> Option<Vec<Selection<'a>>> {
    // A retry spends only the exact roots delivered by the source switch. Resolve
    // and lock every root in instance order before entering the shared burn loop.
    let mut selected = Vec::new();
    if let Some(limit) = callback
        .effects
        .scene
        .as_ref()
        .filter(|scene| scene.ground_conversion)
        .and_then(|scene| scene.retry_transfers)
    {
        let [offering] = offerings.as_slice() else {
            return None;
        };
        if context.scene_inputs.is_empty()
            || context.scene_inputs.len() > usize::from(limit)
            || !context
                .scene_inputs
                .windows(2)
                .all(|pair| pair[0] < pair[1])
        {
            return None;
        }
        selected.extend(
            context
                .scene_inputs
                .iter()
                .map(|id| (*offering, Some(id.as_slice()))),
        );
    } else {
        selected.extend(offerings.into_iter().map(|offering| {
            (
                offering,
                context
                    .survey
                    .as_ref()
                    .map(|survey| survey.source.as_slice()),
            )
        }));
    }
    Some(selected)
}
