//! Chosen native USE access retains the donor's personal Crystal 13 prerequisite.
use super::world_callbacks::{Callback, Position, Trigger};

/// Explicit Oteryn geometry; retained B3 source tiles are walkable and non-house.
/// The portable 1949 profile does not establish map custody: the current Channel
/// installs immovable Added Items and resolves their real handle/revision.
#[derive(Debug, Clone, Copy)]
pub struct NativePortal {
    pub key: &'static str,
    pub source_key: &'static str,
    pub position: Position,
    pub appearance: u16,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalogue<'a> {
    #[serde(rename = "source")]
    _source: &'a str,
    bindings: [(Position, u16); 3],
}

// A malformed embedded catalogue is a build defect.
#[allow(clippy::expect_used)]
static CATALOGUE: std::sync::LazyLock<Catalogue<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/quests/deepling-portals.json"
    ))
    .expect("invalid embedded deepling-portals catalogue")
});

#[allow(clippy::expect_used)] // Key order is shared with the world callback gates.
static PORTALS: std::sync::LazyLock<[NativePortal; 3]> = std::sync::LazyLock::new(|| {
    #[derive(serde::Deserialize)]
    struct Keys<'a> {
        #[serde(borrow)]
        deepling_bosses: [&'a str; 6],
    }
    let keys: Keys = serde_json::from_str(include_str!(
        "../../../../../content/quests/native-facts/world-callbacks.json"
    ))
    .expect("Deepling callback keys");
    std::array::from_fn(|i| {
        let (position, appearance) = CATALOGUE.bindings[i];
        NativePortal {
            key: keys.deepling_bosses[i],
            source_key: keys.deepling_bosses[i + 3],
            position,
            appearance,
        }
    })
});
#[test]
fn embedded_portals_loads() {
    std::sync::LazyLock::force(&PORTALS);
}

/// Preserve array indexing and by-value iteration for the scheduler.
pub struct Portals;
pub const BINDINGS: Portals = Portals;
impl std::ops::Deref for Portals {
    type Target = [NativePortal; 3];
    fn deref(&self) -> &Self::Target {
        &PORTALS
    }
}
impl IntoIterator for Portals {
    type Item = NativePortal;
    type IntoIter = std::array::IntoIter<NativePortal, 3>;
    fn into_iter(self) -> Self::IntoIter {
        (*PORTALS).into_iter()
    }
}

/// Added-entry matching joins its existing physical identity and revision owner.
pub fn matches(key: &str, position: Position, appearance: u16) -> bool {
    BINDINGS.iter().any(|binding| {
        binding.key == key && binding.position == position && binding.appearance == appearance
    })
}

/// Preserve the existing donor's personal Crystal 13 predicate and destination.
/// Only native geometry/USE activation is adapted. No UID is fabricated in B3.
pub fn callbacks(source: &[Callback]) -> Result<Vec<Callback>, String> {
    let mut result = Vec::with_capacity(BINDINGS.len());
    for binding in BINDINGS {
        let mut callback = source
            .iter()
            .find(|callback| callback.key == binding.source_key)
            .cloned()
            .ok_or_else(|| format!("missing Deepling boss source {}", binding.source_key))?;
        if callback.storage.len() != 1
            || callback.storage[0].minimum != 13
            || callback.storage[0].maximum != 13
            || callback.storage[0].set != 13
            || callback.teleport.is_none()
        {
            return Err(format!(
                "changed Deepling boss source {}",
                binding.source_key
            ));
        }
        callback.key = binding.key.into();
        callback.trigger = Trigger::Use;
        callback.selector.position = Some(binding.position);
        callback.selector.appearance = Some(binding.appearance);
        callback.selector.unique = None;
        callback.selector.action = None;
        callback.sources.push(concat!(
            "crystal:201189f871d23597b82caf88fd611454a2ddefb8:",
            "data-global/scripts/quests/deeplings_worldchange/movements_deepling_bosses.lua:2-4; ",
            "CHOSEN_OTERYN_NATIVE_USE_GEOMETRY_NOT_DONOR_POSITION_OR_UID",
        ).into());
        result.push(callback);
    }
    Ok(result)
}

#[cfg(test)]
#[test]
fn deepling_catalogue_invariants() {
    assert_eq!(
        BINDINGS
            .iter()
            .map(|b| b.position)
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        3
    );
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]
    use super::*;

    #[test]
    fn worldchg_deepling_native_boss_access_retains_crystal_thirteen() {
        let source = super::super::world_callbacks::load().expect("source callbacks");
        let native = callbacks(&source).expect("native access");
        assert_eq!(native.len(), 3);
        assert!(
            callbacks(&[]).is_err(),
            "missing donor callbacks cannot fabricate access"
        );
        for (callback, binding) in native.iter().zip(BINDINGS) {
            let donor = source
                .iter()
                .find(|c| c.key == binding.source_key)
                .expect("donor");
            assert_eq!(callback.trigger, Trigger::Use);
            assert_eq!(
                super::super::world_callbacks::world_change_requirement(&callback.key),
                Some(("deeplings", Some(3)))
            );
            assert_eq!(callback.teleport, donor.teleport);
            assert_eq!(
                callback.storage, donor.storage,
                "existing personal Crystal 13 is unchanged"
            );
            assert_eq!(callback.storage[0].minimum, 13);
            assert_eq!(callback.storage[0].maximum, 13);
            assert_eq!(callback.storage[0].set, 13);
            assert!(callback.selector.unique.is_none() && callback.selector.action.is_none());
            assert!(matches(&callback.key, binding.position, 1949));
            assert!(!matches(&callback.key, binding.position, 1948));
            assert!(!matches(
                &callback.key,
                Position {
                    x: binding.position.x + 1,
                    ..binding.position
                },
                1949
            ));
        }
        assert_eq!(
            BINDINGS.map(|b| b.position),
            [
                Position {
                    x: 33637,
                    y: 31376,
                    floor: -9
                },
                Position {
                    x: 33637,
                    y: 31377,
                    floor: -9
                },
                Position {
                    x: 33637,
                    y: 31379,
                    floor: -9
                }
            ]
        );
    }
}
