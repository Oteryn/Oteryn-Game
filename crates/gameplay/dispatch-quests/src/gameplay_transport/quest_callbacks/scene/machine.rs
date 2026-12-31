//! Resolve every part against the live map. Scene staging checks the revisions
//! again and publishes the source, remote forms and actions as a single edit.
use super::*;

pub(crate) fn prepare(
    map: &BundleMap,
    callback: &Callback,
    after: &mut EntryFacts,
) -> Result<Option<QuestCallbackProjection>, UseDisposition> {
    let reject = UseDisposition::Rejected;
    let machine = callback
        .effects
        .scene
        .as_ref()
        .and_then(|s| s.machine.as_ref())
        .ok_or(reject)?;
    let source = tile(callback.selector.position.ok_or(reject)?);
    let ordinal = u8::try_from(callback.selector.ordinal.ok_or(reject)?).map_err(|_| reject)?;
    let key = placement_key(source, ordinal).ok_or(reject)?;
    if map.facts.house_tile(source)
        || after.appearance_id != machine.source[0]
        || machine
            .required_action
            .is_some_and(|a| map.facts.action_at(key) != Some(a))
    {
        return Err(reject);
    }
    let form = |appearance| {
        map.facts
            .movement_item_facts(appearance)
            .filter(|f| !f.pickupable)
            .ok_or(reject)
    };
    let mut mutations = Vec::new();
    for target in &machine.targets {
        let pos = tile(target.position);
        let key = placement_key(pos, target.ordinal).ok_or(reject)?;
        let revision = map.facts.object_revision(key);
        let base = map
            .overlay
            .base()
            .tile(pos.x, pos.y, pos.floor)
            .ok_or(reject)?;
        let (id, _) = base
            .ids()
            .iter()
            .zip(base.depths())
            .filter(|(_, depth)| **depth == 0)
            .nth(usize::from(target.ordinal))
            .ok_or(reject)?;
        let live = map
            .facts
            .base_entry(pos, target.ordinal, *id)
            .ok_or(reject)?;
        if map.facts.house_tile(pos)
            || map.facts.base_hidden(key)
            || live.pickupable
            || live.appearance_id != target.forms[0]
        {
            return Err(reject);
        }
        let action = if target.actions.is_empty() {
            None
        } else {
            let current = map.facts.action_at(key);
            let next = target
                .actions
                .windows(2)
                .find(|pair| pair[0] == current)
                .ok_or(reject)?;
            Some(next[1])
        };
        mutations.push(QuestSceneMutation::Replace {
            key,
            revision,
            facts: form(target.forms[1])?,
            passable: target.passable,
            action,
        });
    }
    if machine.source[0] != machine.source[1] {
        *after = form(machine.source[1])?;
    }
    Ok(Some(QuestCallbackProjection::Scene {
        mutations,
        remove_self: false,
        source_reset: None,
    }))
}
