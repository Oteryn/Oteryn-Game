//! Source field identity conversion and safe-world eligibility, without Item authority.

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct FieldItems {
    pvp: [(u32, u32); 5],
    safe: [(u32, u32); 2],
}

// Invalid embedded content is a build defect. Never use a partial catalogue.
#[allow(clippy::expect_used)]
static FIELD_ITEMS: std::sync::LazyLock<FieldItems> = std::sync::LazyLock::new(|| {
    let data: FieldItems = serde_json::from_str(include_str!(
        "../../../../../content/combat/field-items.json"
    ))
    .expect("invalid field-items content");
    assert!(
        data.pvp
            .iter()
            .chain(&data.safe)
            .all(|&(from, to)| from != 0 && to != 0)
    );
    data
});

#[test]
fn loads_field_items() {
    std::sync::LazyLock::force(&FIELD_ITEMS);
}

pub fn select_safe_field(
    source_id: u32,
    world_no_pvp: bool,
    target_no_pvp: Option<bool>,
) -> Result<u32, &'static str> {
    let no_pvp = target_no_pvp.ok_or("field tile PvP policy unknown")?;
    // Creation and contact join the current fenced PvP owner. Normal Worlds
    // retain harmful identities; safe World/tile conversion remains source exact.
    // Canary999025 combat.cpp1189–1244 and utils_definitions.hpp589–603.
    Ok(select_source_field_id(
        source_id,
        true,
        no_pvp,
        world_no_pvp,
    ))
}

/// Shared exact source Item identity normalization; current World/tile policy remains mandatory.
/// Pure helper grants no creature timer or durable Item authority.
pub fn select_source_field_id(
    source_id: u32,
    player_owned: bool,
    no_pvp: bool,
    world_no_pvp: bool,
) -> u32 {
    let convert = |table: &[(u32, u32)], id: u32| {
        table
            .iter()
            .find_map(|&(from, to)| (from == id).then_some(to))
            .unwrap_or(id)
    };
    let pvp = convert(&FIELD_ITEMS.pvp, source_id);
    if player_owned && (no_pvp || world_no_pvp) {
        convert(&FIELD_ITEMS.safe, pvp)
    } else {
        pvp
    }
}
#[cfg(test)]
mod source_field_selection_tests {
    use super::*;
    #[test]
    fn source_field_ids_apply_safe_world_conversion_only_to_actual_player_owned_casters() {
        for (source, safe) in [(2118, 2118), (2122, 2135), (105, 2134)] {
            assert_eq!(select_source_field_id(source, false, true, true), source);
            assert_eq!(select_source_field_id(source, true, false, false), source);
            assert_eq!(select_source_field_id(source, true, true, false), safe);
            assert_eq!(select_source_field_id(source, true, false, true), safe);
        }
        assert_eq!(select_source_field_id(2123, true, false, false), 2118);
        assert_eq!(select_source_field_id(2123, true, true, false), 2118);
    }
}

#[cfg(test)]
mod safe_field_tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    #[test]
    fn qualified_safe_context_keeps_source_conversion_and_decay_ids() {
        for (source, selected) in [
            (2123, 2118),
            (2118, 2118),
            (2121, 2134),
            (105, 2134),
            (2126, 2135),
            (2122, 2135),
            (2124, 2119),
            (2125, 2120),
            (2119, 2119),
            (2120, 2120),
        ] {
            assert_eq!(
                select_safe_field(source, true, Some(false)).unwrap(),
                selected
            );
            assert_eq!(
                select_safe_field(source, false, Some(true)).unwrap(),
                selected
            );
            assert_eq!(
                select_safe_field(source, false, Some(true)).unwrap(),
                selected
            );
        }
    }

    #[test]
    fn changing_world_context_selects_the_matching_harmful_identity() {
        for source in [2123, 2121, 2126] {
            assert!(select_safe_field(source, false, Some(true)).is_ok());
            assert_eq!(
                select_safe_field(source, false, Some(false)).unwrap(),
                select_source_field_id(source, true, false, false)
            );
            assert_eq!(
                select_safe_field(source, true, Some(false)).unwrap(),
                select_source_field_id(source, true, true, false)
            );
            assert!(select_safe_field(source, true, Some(false)).is_ok());
        }
    }

    #[test]
    fn unknown_tile_policy_is_unavailable_even_in_a_no_pvp_world() {
        for mode in [true, false, false] {
            assert!(select_safe_field(2123, mode, None).is_err());
        }
    }
}
