//! Closed map/tool metadata for the source paint action; registration is separate.
#[cfg(test)]
use super::PAINT;
use super::targets;
use crate::quest::{native_rules::NativeRule, world_callbacks::Callback};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema: u32,
    callbacks: Vec<Callback>,
}

// Read the source directly. The world callback validator calls admitted itself.
static SEALS: std::sync::LazyLock<Result<Vec<Callback>, String>> = std::sync::LazyLock::new(|| {
    let mut source: Document = serde_json::from_str(include_str!(
        "../../../../../../content/quests/world-callbacks/ice-islands-seals.json"
    ))
    .map_err(|error| error.to_string())?;
    source
        .callbacks
        .retain(|row| matches!(row.native_rule, Some(NativeRule::IceSealPaint { .. })));
    if source.schema != 1 || source.callbacks.len() != usize::from(targets::TARGET_COUNT) {
        return Err("invalid native seal catalogue".into());
    }
    for (seal, row) in (0..targets::TARGET_COUNT).zip(&source.callbacks) {
        let target = targets::target(seal).ok_or("unknown native seal")?;
        let native = row
            .selector
            .native
            .as_ref()
            .ok_or("missing seal selector")?;
        let pos = &native.position;
        if row.native_rule != Some(NativeRule::IceSealPaint { seal })
            || target.position != (pos.x, pos.y, pos.floor)
            || target.ordinal != native.ordinal
            || native.appearance == 0
            || row.quest != super::QUEST
        {
            return Err("invalid native seal binding".into());
        }
    }
    Ok(source.callbacks)
});

/// Parses the large embedded content of this module before the node serves.
pub fn preload_content() {
    assert!(SEALS.is_ok(), "invalid embedded ice seals");
}

fn lookup(seal: u16) -> Result<&'static Callback, String> {
    SEALS
        .as_ref()
        .map_err(Clone::clone)?
        .get(usize::from(seal))
        .ok_or_else(|| "unknown native seal".into())
}

pub(super) fn appearance(seal: u16) -> Option<u16> {
    Some(lookup(seal).ok()?.selector.native.as_ref()?.appearance)
}

pub fn definition(seal: u16) -> Result<Callback, String> {
    lookup(seal).cloned()
}

pub(crate) fn admitted(candidate: &Callback, seal: u16) -> bool {
    lookup(seal).is_ok_and(|expected| candidate == expected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quest::world_callbacks;

    #[test]
    fn every_checked_seal_has_one_closed_tool_transform_and_reset() -> Result<(), String> {
        let definitions = (0..targets::TARGET_COUNT)
            .map(definition)
            .collect::<Result<Vec<_>, _>>()?;
        world_callbacks::validate_callbacks(&definitions)?;
        assert_eq!(definitions.len(), 198);
        assert!(definition(targets::TARGET_COUNT).is_err());
        for callback in definitions {
            assert_eq!(callback.effects.transform, Some(7252));
            assert_eq!(callback.effects.reset_after_ms, Some(30000));
            assert_eq!(
                callback.effects.magic.as_ref().map(|magic| magic.effect),
                Some(9)
            );
        }
        Ok(())
    }

    #[test]
    fn source_binding_cannot_be_renamed_or_turned_into_a_different_reward() -> Result<(), String> {
        let original = serde_json::to_value(definition(0)?).map_err(|error| error.to_string())?;
        for case in 0..17 {
            let mut bad = original.clone();
            match case {
                0 => bad["key"] = "oteryn:quest-callback/ice-islands/renamed".into(),
                1 => bad["selector"]["native"]["position"]["floor"] = (-8).into(),
                2 => bad["selector"]["native"]["ordinal"] = 1.into(),
                3 => bad["selector"]["native"]["appearance"] = 7252.into(),
                4 => bad["native_rule"]["seal"] = 1.into(),
                5 => bad["item_on_target"] = serde_json::Value::Null,
                6 => bad["item_on_target"]["reusable"] = false.into(),
                7 => bad["item_on_target"]["count"] = 2.into(),
                8 => bad["item_on_target"]["item"] = "oteryn:item.tibia.i7254".into(),
                9 => bad["item_on_target"]["replacement"] = PAINT.into(),
                10 => bad["effects"]["transform"] = 7178.into(),
                11 => bad["effects"]["reset_after_ms"] = 30001.into(),
                12 => bad["effects"]["magic"]["effect"] = 18.into(),
                13 => bad["storage"][0]["minimum"] = 7.into(),
                14 => bad["sources"] = serde_json::json!([]),
                15 => bad["experience"] = 100.into(),
                _ => {
                    bad["selector"]["position"] =
                        serde_json::json!({"x":31964,"y":31203,"floor":-7})
                }
            }
            let document = serde_json::json!({"schema":1,"callbacks":[bad]}).to_string();
            assert!(
                world_callbacks::parse(&document).is_err(),
                "mutation {case}"
            );
        }
        Ok(())
    }
}
