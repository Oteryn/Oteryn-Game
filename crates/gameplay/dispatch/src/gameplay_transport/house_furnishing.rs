//! WRAP-1 House-owned furniture and fluid transitions.
// Furniture conversions are drafted by `house_wrap` and fenced again by the durable owner.

use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Wrap,
    // Purchased decoration-kit metadata unwraps before this generic transition.
    #[cfg_attr(not(test), allow(dead_code))]
    Unwrap,
    // Retained deterministic rules slice; this command admits furniture wrap/unwrap only.
    #[cfg_attr(not(test), allow(dead_code))]
    PlaceKit,
    // Retained deterministic rules slice; this command admits furniture wrap/unwrap only.
    #[cfg_attr(not(test), allow(dead_code))]
    WeaponHit,
    // Retained deterministic rules slice; this command admits furniture wrap/unwrap only.
    #[cfg_attr(not(test), allow(dead_code))]
    Fill,
    // Retained deterministic rules slice; this command admits furniture wrap/unwrap only.
    #[cfg_attr(not(test), allow(dead_code))]
    PourGround,
    // Retained deterministic rules slice; this command admits furniture wrap/unwrap only.
    #[cfg_attr(not(test), allow(dead_code))]
    PourContainer,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule<'a> {
    pub action: Action,
    pub source: &'a str,
    pub output: &'a str,
    pub amount: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub definition: String,
    pub amount: u32,
    pub liquid: Option<String>,
    pub hit_points: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Authority {
    pub generation: u64,
    pub acl_revision: u64,
    pub may_edit: bool,
}

/// Persisted by the physical House owner. The transition is deterministic so retrying the same
/// expected revision cannot duplicate a kit, remains, or liquid.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct State {
    pub revision: u64,
    pub house: BTreeMap<u64, Item>,
    pub inventory: BTreeMap<u64, Item>,
    pub ground_liquids: BTreeMap<u64, (String, u32)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    pub revision: u64,
    pub generation: u64,
    pub acl_revision: u64,
    pub action: Action,
    pub source: u64,
    pub target: Option<u64>,
    /// Pre-sampled uniform roll in 1..=7 from the production command owner.
    pub destruction_roll: u8,
}

impl State {
    pub fn apply(
        &mut self,
        authority: Authority,
        command: &Command,
        rules: &[Rule<'_>],
    ) -> UseDisposition {
        if (self.revision, authority.generation, authority.acl_revision)
            != (command.revision, command.generation, command.acl_revision)
        {
            return UseDisposition::StaleState;
        }
        if !authority.may_edit {
            return UseDisposition::NothingToUse;
        }
        let Some(before) = self
            .house
            .get(&command.source)
            .cloned()
            .or_else(|| self.inventory.get(&command.source).cloned())
        else {
            return UseDisposition::StaleState;
        };
        let Some(rule) = rules
            .iter()
            .find(|rule| rule.action == command.action && rule.source == before.definition)
        else {
            return UseDisposition::NothingToUse;
        };
        match command.action {
            Action::Wrap => {
                self.house.remove(&command.source);
                self.inventory.insert(
                    command.source,
                    Item {
                        definition: rule.output.into(),
                        ..before
                    },
                );
            }
            Action::Unwrap | Action::PlaceKit => {
                if self.inventory.remove(&command.source).is_none() {
                    return UseDisposition::NothingToUse;
                }
                self.house.insert(
                    command.source,
                    Item {
                        definition: rule.output.into(),
                        ..before
                    },
                );
            }
            Action::WeaponHit => {
                let Some(item) = self.house.get_mut(&command.source) else {
                    return UseDisposition::NothingToUse;
                };
                if item.hit_points > rule.amount {
                    item.hit_points -= rule.amount;
                } else if command.destruction_roll == 1 {
                    *item = Item {
                        definition: rule.output.into(),
                        amount: 1,
                        liquid: None,
                        hit_points: 0,
                    };
                }
            }
            Action::Fill => {
                let Some(target) = command.target.and_then(|id| self.inventory.get_mut(&id)) else {
                    return UseDisposition::StaleState;
                };
                if target.liquid.is_some() || before.liquid.is_none() {
                    return UseDisposition::NothingToUse;
                }
                target.liquid = before.liquid;
                target.amount = rule.amount;
            }
            Action::PourGround => {
                let Some(source) = self.inventory.get_mut(&command.source) else {
                    return UseDisposition::NothingToUse;
                };
                let Some(liquid) = source.liquid.take() else {
                    return UseDisposition::NothingToUse;
                };
                let amount = source.amount;
                source.amount = 0;
                self.ground_liquids
                    .insert(command.target.unwrap_or_default(), (liquid, amount));
            }
            Action::PourContainer => {
                let Some(target_id) = command.target.filter(|id| *id != command.source) else {
                    return UseDisposition::NothingToUse;
                };
                let Some(mut source) = self.inventory.remove(&command.source) else {
                    return UseDisposition::NothingToUse;
                };
                let accepted = self.inventory.get_mut(&target_id).is_some_and(|target| {
                    if target.liquid.is_none() && source.liquid.is_some() {
                        target.liquid = source.liquid.take();
                        target.amount = source.amount;
                        source.amount = 0;
                        true
                    } else {
                        false
                    }
                });
                self.inventory.insert(command.source, source);
                if !accepted {
                    return UseDisposition::NothingToUse;
                }
            }
        }
        self.revision += 1;
        UseDisposition::Committed
    }
}

/// Production command boundary. House admission supplies the current authority; `None` is the
/// deliberate refusal for a Channel/outdoor session. The mutable state is borrowed from the
/// physical House owner, so no transport copy can commit an effect.
pub fn dispatch(
    state: &mut State,
    authority: Option<Authority>,
    command: &Command,
    rules: &[Rule<'_>],
) -> UseDisposition {
    authority.map_or(UseDisposition::NothingToUse, |current| {
        state.apply(current, command, rules)
    })
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    fn rules() -> Vec<Rule<'static>> {
        vec![
            Rule {
                action: Action::Wrap,
                source: "chair",
                output: "chair-kit",
                amount: 0,
            },
            Rule {
                action: Action::PlaceKit,
                source: "chair-kit",
                output: "chair",
                amount: 0,
            },
            Rule {
                action: Action::Unwrap,
                source: "chair-kit",
                output: "chair",
                amount: 0,
            },
            Rule {
                action: Action::WeaponHit,
                source: "chair",
                output: "wood-remains",
                amount: 2,
            },
            Rule {
                action: Action::Fill,
                source: "well",
                output: "",
                amount: 10,
            },
            Rule {
                action: Action::PourGround,
                source: "vial",
                output: "",
                amount: 0,
            },
            Rule {
                action: Action::PourContainer,
                source: "vial",
                output: "",
                amount: 0,
            },
        ]
    }
    fn auth(access: bool) -> Authority {
        Authority {
            generation: 4,
            acl_revision: 7,
            may_edit: access,
        }
    }
    fn cmd(action: Action, source: u64, target: Option<u64>, revision: u64) -> Command {
        Command {
            revision,
            generation: 4,
            acl_revision: 7,
            action,
            source,
            target,
            destruction_roll: 1,
        }
    }
    #[test]
    fn operations_are_atomic_and_fresh_acl_fenced() {
        let mut state = State::default();
        state.house.insert(
            1,
            Item {
                definition: "chair".into(),
                amount: 1,
                liquid: None,
                hit_points: 3,
            },
        );
        state.house.insert(
            2,
            Item {
                definition: "well".into(),
                amount: 1,
                liquid: Some("water".into()),
                hit_points: 0,
            },
        );
        for id in [3, 4] {
            state.inventory.insert(
                id,
                Item {
                    definition: "vial".into(),
                    amount: 0,
                    liquid: None,
                    hit_points: 0,
                },
            );
        }
        state.inventory.insert(
            5,
            Item {
                definition: "chair-kit".into(),
                amount: 1,
                liquid: None,
                hit_points: 3,
            },
        );
        assert_eq!(
            dispatch(&mut state, None, &cmd(Action::Wrap, 1, None, 0), &rules()),
            UseDisposition::NothingToUse
        );
        assert_eq!(
            dispatch(
                &mut state,
                Some(auth(false)),
                &cmd(Action::Wrap, 1, None, 0),
                &rules()
            ),
            UseDisposition::NothingToUse
        );
        for (revision, command) in [
            (0, cmd(Action::Wrap, 1, None, 0)),
            (1, cmd(Action::PlaceKit, 1, None, 1)),
            (2, cmd(Action::Unwrap, 5, None, 2)),
            (3, cmd(Action::WeaponHit, 1, None, 3)),
            (4, cmd(Action::WeaponHit, 1, None, 4)),
            (5, cmd(Action::Fill, 2, Some(3), 5)),
            (6, cmd(Action::PourContainer, 3, Some(4), 6)),
            (7, cmd(Action::PourGround, 4, Some(99), 7)),
        ] {
            assert_eq!(state.revision, revision);
            assert_eq!(
                dispatch(&mut state, Some(auth(true)), &command, &rules()),
                UseDisposition::Committed
            );
        }
        assert_eq!(state.house[&1].definition, "wood-remains");
        assert_eq!(state.ground_liquids[&99], ("water".into(), 10));
        assert_eq!(
            dispatch(
                &mut state,
                Some(auth(true)),
                &cmd(Action::Wrap, 1, None, 7),
                &rules()
            ),
            UseDisposition::StaleState
        );
    }

    #[test]
    fn refused_fluid_transfer_does_not_lose_the_source_liquid() {
        let mut state = State::default();
        state.inventory.insert(
            1,
            Item {
                definition: "vial".into(),
                amount: 10,
                liquid: Some("water".into()),
                hit_points: 0,
            },
        );
        state.inventory.insert(
            2,
            Item {
                definition: "vial".into(),
                amount: 10,
                liquid: Some("oil".into()),
                hit_points: 0,
            },
        );
        let before = state.clone();

        assert_eq!(
            dispatch(
                &mut state,
                Some(auth(true)),
                &cmd(Action::PourContainer, 1, Some(2), 0),
                &rules(),
            ),
            UseDisposition::NothingToUse
        );
        assert_eq!(state, before);
    }
}

// Crystal 201189f8, data-crystal/scripts/actions/other/destroy.lua:1-251.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct HouseFurnishingContent {
    #[serde(rename = "source")]
    _source: &'static str,
    remains: [(u32, u32, u32, u32); 3],
    destroy_weapons: Vec<u32>,
}
// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static DESTRUCTION: std::sync::LazyLock<HouseFurnishingContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/houses/destroy-weapons.json"
    ))
    .expect("invalid house furnishing content")
});

#[test]
fn house_furnishing_content_invariants() {
    assert_eq!(DESTRUCTION.remains.len(), 3);
    assert!(DESTRUCTION.remains.windows(2).all(|w| w[0].0 < w[1].0));
    assert!(DESTRUCTION.remains.iter().all(|r| r.0 == r.2 && r.3 > 0));
}

static DESTROY_WEAPONS: std::sync::LazyLock<&[u32]> =
    std::sync::LazyLock::new(|| &DESTRUCTION.destroy_weapons);

pub(super) fn is_destroy_weapon(item_id: u32) -> bool {
    DESTROY_WEAPONS.binary_search(&item_id).is_ok()
}
pub(super) fn destroy_roll_succeeds(roll: u8, attack: i32) -> bool {
    (1..=80).contains(&roll) && i32::from(roll) <= attack.max(10)
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct DestroyRemains {
    pub item_id: u32,
    pub decay_target: u32,
    pub duration_ms: u32,
}
impl DestroyRemains {
    pub(super) const fn new(item_id: u32, decay_target: u32, duration_ms: u32) -> Self {
        Self {
            item_id,
            decay_target,
            duration_ms,
        }
    }
}
pub(super) fn destroy_remains(item_id: u32) -> Option<DestroyRemains> {
    DESTRUCTION
        .remains
        .iter()
        .find(|r| r.0 == item_id)
        .map(|&(_, item, target, duration)| DestroyRemains::new(item, target, duration))
}
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod destroy_tests {
    use super::*;

    #[test]
    fn wooden_bars_destroy_remains_resolve_in_pinned_generation()
    -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| {
                use crate::content::native_gameplay::test_support::activated_with_loot_tables;
                use crate::content::{ReferenceItemField, native_gameplay_test_world_id};
                use crate::durability::item_mint::TypedDefinitionRef;
                use oteryn_gameplay_items::item_ref_admission::generation_ground_item_facts;

                let (controller, _) =
                    activated_with_loot_tables(native_gameplay_test_world_id()?, None);
                let native = controller
                    .active()
                    .and_then(|generation| generation.native_gameplay())
                    .ok_or("missing active native gameplay")?;
                let index = native.item_index().ok_or("missing active item index")?;
                let remains = destroy_remains(2295).ok_or("wooden bars must be destroyable")?;
                assert_eq!(remains.item_id, 3145);

                let definition = |id| -> Result<TypedDefinitionRef, String> {
                    let key = format!("oteryn:item.tibia.i{id}");
                    Ok(TypedDefinitionRef {
                        family: "Item".into(),
                        revision_ref: index.revision(&key).ok_or_else(|| key.clone())?.into(),
                        production_key: key,
                    })
                };
                let bars = definition(2295)?;
                let broken = definition(remains.item_id)?;
                for (definition, blocks_movement) in [(&bars, true), (&broken, false)] {
                    let facts = generation_ground_item_facts(native, definition)
                        .map_err(|error| format!("{}: {error:?}", definition.production_key))?;
                    assert_eq!(&facts.definition, definition);
                    assert_eq!(
                        facts.stack,
                        crate::durability::item_transfer::ItemStackClass::Unknown
                    );
                    let policy = native
                        .item_policy(&definition.production_key, &definition.revision_ref)
                        .ok_or("missing wooden bars policy")?;
                    let record = policy.record();
                    assert_eq!(record.attributes.blocks_movement, Some(blocks_movement));
                    assert!(!record.admission.materializable);
                }

                let policy = native
                    .item_policy(&broken.production_key, &broken.revision_ref)
                    .ok_or("missing trashed wooden bars policy")?;
                let ReferenceItemField::Known(temporal) = &policy.record().semantics.temporal
                else {
                    return Err("missing trashed wooden bars decay".into());
                };
                let ReferenceItemField::Known(duration) = temporal.duration else {
                    return Err("missing trashed wooden bars duration".into());
                };
                let ReferenceItemField::Known(target) = &temporal.decay_target else {
                    return Err("missing trashed wooden bars decay target".into());
                };
                assert_eq!(duration.0, u64::from(remains.duration_ms));
                assert_eq!(remains.decay_target, 2295);
                assert_eq!(target.key, bars.production_key);
                assert_eq!(target.revision, bars.revision_ref);
                Ok(())
            })?
            .join()
            .map_err(|_| "wooden bars native content thread panicked")?
    }

    #[test]
    fn destroy_roll_uses_inclusive_eighty_sided_attack_threshold() {
        for attack in [0, 9, 10] {
            for roll in 0..=u8::MAX {
                assert_eq!(
                    destroy_roll_succeeds(roll, attack),
                    (1..=10).contains(&roll)
                );
            }
        }
        for roll in 0..=u8::MAX {
            assert_eq!(destroy_roll_succeeds(roll, 40), (1..=40).contains(&roll));
            assert_eq!(destroy_roll_succeeds(roll, 80), (1..=80).contains(&roll));
        }
    }
    #[test]
    fn destroy_remains_match_crystal_decay_pairs() {
        assert_eq!(
            destroy_remains(2295),
            Some(DestroyRemains::new(3145, 2295, 120_000))
        );
        assert_eq!(
            destroy_remains(2296),
            Some(DestroyRemains::new(3146, 2296, 120_000))
        );
        assert_eq!(
            destroy_remains(4995),
            Some(DestroyRemains::new(4996, 4995, 300_000))
        );
        assert_eq!(destroy_remains(3145), None);
    }
    #[test]
    fn destroy_weapons_are_the_exact_sorted_crystal_set() {
        assert_eq!(DESTROY_WEAPONS.len(), 249);
        use sha2::{Digest, Sha256};
        let digest: [u8; 32] = DESTROY_WEAPONS
            .iter()
            .fold(Sha256::new(), |hash, id| {
                hash.chain_update(id.to_be_bytes())
            })
            .finalize()
            .into();
        assert_eq!(
            digest,
            [
                242, 205, 21, 190, 71, 106, 16, 26, 158, 227, 211, 186, 162, 52, 146, 86, 71, 218,
                17, 66, 184, 197, 196, 243, 129, 10, 237, 195, 125, 206, 39, 124
            ]
        );
        assert!(DESTROY_WEAPONS.windows(2).all(|v| v[0] < v[1]));
        for id in 0..=50169 {
            assert_eq!(is_destroy_weapon(id), DESTROY_WEAPONS.contains(&id));
        }
        for id in [860, 7452, 50163, 50164, 50165, 50168] {
            assert!(is_destroy_weapon(id));
        }
        for id in [859, 3277, 3345, 50166, 50167, 50169] {
            assert!(!is_destroy_weapon(id));
        }
    }
}
