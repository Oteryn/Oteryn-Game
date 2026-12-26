//! WRITE-1: current Native Content to the bounded rewrite leaf policy.
//! A qualified profile supplies immutable expected facts, never current custody
//! or activation authority. The durability writer independently checks those.

use crate::content::native_gameplay::{
    NativeGameplayState, NativeItemAdmission, NativeItemDestination, NativeItemStackClass,
    NativeProductionItemDefinition,
};
use crate::content::{ReferenceItemField, ReferenceItemSemantics};
use crate::domain::item_definition::TypedDefinitionRef;
use crate::durability::item_text::{ItemTextWriteError, MailTextPolicy};

type Result<T> = std::result::Result<T, ItemTextWriteError>;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct MailSupplies {
    pub(super) letter: &'static str,
    pub(super) stamped_letter: &'static str,
    pub(super) parcel: &'static str,
    pub(super) stamped_parcel: &'static str,
    pub(super) label: &'static str,
    pub(super) postman: &'static str,
    letter_limit: u32,
    label_limit: u32,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub(super) static MAIL_SUPPLIES: std::sync::LazyLock<MailSupplies> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../content/items/mail-supplies.json"
        ))
        .expect("invalid items/mail-supplies.json")
    });

#[test]
fn loads_mail_supplies() {
    assert!(
        (1..=4_000).contains(&MAIL_SUPPLIES.letter_limit)
            && (1..=4_000).contains(&MAIL_SUPPLIES.label_limit)
    );
}

pub(super) fn mail_limit_matches(key: &str, maximum: u32) -> bool {
    if key == MAIL_SUPPLIES.letter {
        maximum == MAIL_SUPPLIES.letter_limit
    } else if key == MAIL_SUPPLIES.label {
        maximum == MAIL_SUPPLIES.label_limit
    } else {
        key != MAIL_SUPPLIES.stamped_letter
    }
}

pub trait NativeGameplayMailTextPolicyExt {
    fn mail_text_policy(&self, definition: &TypedDefinitionRef) -> Result<MailTextPolicy>;
}

impl NativeGameplayMailTextPolicyExt for NativeGameplayState {
    /// Sole producer of MailTextPolicy: lookup is in this decoded generation;
    /// the exact definition and this generation's digest travel together.
    fn mail_text_policy(&self, definition: &TypedDefinitionRef) -> Result<MailTextPolicy> {
        let policy = self
            .item_policy(&definition.production_key, &definition.revision_ref)
            .ok_or(ItemTextWriteError::NotWritable)?;
        let record = policy.record();
        let maximum = qualified_profile(
            &record.production_definition,
            &record.admission,
            &record.semantics,
            definition,
        )?;
        let mut result = MailTextPolicy::from_qualified_content(
            definition.clone(),
            policy.source_digest(),
            maximum,
        );
        if let ReferenceItemField::Known(text) = &record.semantics.readable_writeable
            && let ReferenceItemField::Known(target) = &text.write_once_target
        {
            let target_policy = self
                .item_policy(&target.key, &target.revision)
                .ok_or(ItemTextWriteError::NotWritable)?;
            let fixed = target_policy.record();
            if !fixed.admission.materializable
                || fixed.admission.stack_class != NativeItemStackClass::NonStackable
                || !fixed
                    .admission
                    .legal_destinations
                    .contains(&NativeItemDestination::CharacterInventory)
                || !matches!(&fixed.semantics.readable_writeable, ReferenceItemField::Known(text)
                    if text.readable == ReferenceItemField::Known(true)
                        && text.writeable == ReferenceItemField::Known(false))
            {
                return Err(ItemTextWriteError::NotWritable);
            }
            result.write_once_target = Some(TypedDefinitionRef {
                family: fixed.production_definition.family.clone(),
                production_key: target.key.clone(),
                revision_ref: target.revision.clone(),
            });
        }
        Ok(result)
    }
}

/// Validate actual decoded fields. This helper produces no writable policy;
/// only the NativeGameplayState adapter above supplies the bound generation.
fn qualified_profile(
    definition: &NativeProductionItemDefinition,
    admission: &NativeItemAdmission,
    semantics: &ReferenceItemSemantics,
    requested: &TypedDefinitionRef,
) -> Result<u32> {
    let ReferenceItemField::Known(text) = &semantics.readable_writeable else {
        return Err(ItemTextWriteError::NotWritable);
    };
    let ReferenceItemField::Known(maximum @ 1..=4_000) = text.max_text_length else {
        return Err(ItemTextWriteError::NotWritable);
    };
    // MAIL keeps its accepted limits even if a mismatched content profile is supplied.
    let mail_limit_matches = mail_limit_matches(&requested.production_key, maximum);
    if definition.family != "Item"
        || definition.family != requested.family
        || definition.production_key != requested.production_key
        || definition.revision_ref != requested.revision_ref
        || !mail_limit_matches
        || !admission.materializable
        || admission.stack_class != NativeItemStackClass::NonStackable
        || !admission
            .legal_destinations
            .contains(&NativeItemDestination::CharacterInventory)
        || !matches!(
            &semantics.readable_writeable,
            ReferenceItemField::Known(text)
                if text.readable == ReferenceItemField::Known(true)
                    && text.writeable == ReferenceItemField::Known(true)
                    && text.max_text_length == ReferenceItemField::Known(maximum)
                    && (matches!(text.write_once_target, ReferenceItemField::NotApplicable)
                        || matches!(&text.write_once_target, ReferenceItemField::Known(target)
                            if ![MAIL_SUPPLIES.letter, MAIL_SUPPLIES.label].contains(&requested.production_key.as_str())
                                && target.key != requested.production_key && !target.key.is_empty() && !target.revision.is_empty()))
        )
    {
        return Err(ItemTextWriteError::NotWritable);
    }
    Ok(maximum)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::{ReferenceItemReadableWriteable, ReferenceItemTarget};

    // Explicit unit inputs for the decoded-field validator. These do not create
    // a NativeGameplayState, MailTextPolicy or current/admitted Content fact.
    fn fields(
        key: &str,
        maximum: u32,
    ) -> (
        NativeProductionItemDefinition,
        NativeItemAdmission,
        ReferenceItemSemantics,
        TypedDefinitionRef,
    ) {
        (
            NativeProductionItemDefinition {
                family: "Item".into(),
                production_key: key.into(),
                revision_ref: "definition-r1".into(),
            },
            NativeItemAdmission {
                materializable: true,
                stack_class: NativeItemStackClass::NonStackable,
                legal_destinations: vec![NativeItemDestination::CharacterInventory],
            },
            ReferenceItemSemantics {
                readable_writeable: ReferenceItemField::Known(ReferenceItemReadableWriteable {
                    readable: ReferenceItemField::Known(true),
                    writeable: ReferenceItemField::Known(true),
                    distance_read: ReferenceItemField::Unknown,
                    max_text_length: ReferenceItemField::Known(maximum),
                    write_once_target: ReferenceItemField::NotApplicable,
                }),
                ..ReferenceItemSemantics::default()
            },
            TypedDefinitionRef {
                family: "Item".into(),
                production_key: key.into(),
                revision_ref: "definition-r1".into(),
            },
        )
    }

    #[test]
    fn gap_sv2_i04_explicit_non_mail_write_once_source_is_qualified()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let (definition, admission, mut semantics, requested) =
            fields("oteryn:item.tibia.i2818", 1023);
        let ReferenceItemField::Known(text) = &mut semantics.readable_writeable else {
            return Err("text fixture".into());
        };
        text.write_once_target = ReferenceItemField::Known(ReferenceItemTarget {
            key: "oteryn:item.tibia.i2834".into(),
            revision: "definition-r1".into(),
        });
        assert_eq!(
            qualified_profile(&definition, &admission, &semantics, &requested)?,
            1023
        );
        Ok(())
    }

    #[test]
    fn text_profile_keeps_letter_and_label_limits() {
        for (key, maximum) in [
            ("oteryn:item.tibia.i3505", 1_999),
            ("oteryn:item.tibia.i3507", 79),
        ] {
            let (definition, admission, semantics, requested) = fields(key, maximum);
            assert!(matches!(
                qualified_profile(&definition, &admission, &semantics, &requested),
                Ok(actual) if actual == maximum
            ));
            for different in [0, maximum - 1, maximum + 1] {
                let (_, _, changed, _) = fields(key, different);
                assert!(qualified_profile(&definition, &admission, &changed, &requested).is_err());
            }
        }
    }

    #[test]
    fn text_profile_requires_exact_definition_and_inventory_admission() {
        let (definition, admission, semantics, requested) =
            fields("oteryn:item.tibia.i3505", 1_999);
        for changed in [
            TypedDefinitionRef {
                family: "Creature".into(),
                ..requested.clone()
            },
            TypedDefinitionRef {
                production_key: "oteryn:item.tibia.i3507".into(),
                ..requested.clone()
            },
            TypedDefinitionRef {
                revision_ref: "definition-r2".into(),
                ..requested.clone()
            },
        ] {
            assert!(qualified_profile(&definition, &admission, &semantics, &changed).is_err());
        }
        for destinations in [vec![], vec![NativeItemDestination::Ground]] {
            let changed = NativeItemAdmission {
                legal_destinations: destinations,
                ..admission.clone()
            };
            assert!(qualified_profile(&definition, &changed, &semantics, &requested).is_err());
        }
    }

    #[test]
    fn text_profile_refuses_unadmitted_mail_definitions() {
        let (definition, admission, semantics, requested) =
            fields("oteryn:item.tibia.i3505", 1_999);
        let changed = NativeItemAdmission {
            materializable: false,
            ..admission.clone()
        };
        assert!(qualified_profile(&definition, &changed, &semantics, &requested).is_err());
        let (other, _, _, other_requested) = fields("oteryn:item.tibia.i3506", 1_999);
        assert!(qualified_profile(&other, &admission, &semantics, &other_requested).is_err());
        let changed = NativeProductionItemDefinition {
            family: "Creature".into(),
            ..definition.clone()
        };
        assert!(qualified_profile(&changed, &admission, &semantics, &requested).is_err());
    }

    #[test]
    fn text_profile_refuses_unknown_conflicting_and_write_once_facts()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let (definition, admission, semantics, requested) =
            fields("oteryn:item.tibia.i3505", 1_999);
        let ReferenceItemField::Known(text) = &semantics.readable_writeable else {
            return Err("explicit decoded-field fixture missing readable/writeable facts".into());
        };
        for field in [
            ReferenceItemField::Unknown,
            ReferenceItemField::NotApplicable,
            ReferenceItemField::Conflict,
        ] {
            let changed = ReferenceItemSemantics {
                readable_writeable: field,
                ..semantics.clone()
            };
            assert!(qualified_profile(&definition, &admission, &changed, &requested).is_err());
        }
        for field in [
            ReferenceItemField::Unknown,
            ReferenceItemField::NotApplicable,
            ReferenceItemField::Conflict,
            ReferenceItemField::Known(false),
        ] {
            for writeable in [false, true] {
                let mut changed_text = text.clone();
                if writeable {
                    changed_text.writeable = field.clone();
                } else {
                    changed_text.readable = field.clone();
                }
                let changed = ReferenceItemSemantics {
                    readable_writeable: ReferenceItemField::Known(changed_text),
                    ..semantics.clone()
                };
                assert!(qualified_profile(&definition, &admission, &changed, &requested).is_err());
            }
        }
        for field in [
            ReferenceItemField::Unknown,
            ReferenceItemField::NotApplicable,
            ReferenceItemField::Conflict,
        ] {
            let mut changed_text = text.clone();
            changed_text.max_text_length = field;
            let changed = ReferenceItemSemantics {
                readable_writeable: ReferenceItemField::Known(changed_text),
                ..semantics.clone()
            };
            assert!(qualified_profile(&definition, &admission, &changed, &requested).is_err());
        }
        for field in [
            ReferenceItemField::Unknown,
            ReferenceItemField::Conflict,
            ReferenceItemField::Known(ReferenceItemTarget {
                key: "oteryn:item.tibia.i3506".into(),
                revision: "definition-r1".into(),
            }),
        ] {
            let mut changed_text = text.clone();
            changed_text.write_once_target = field;
            let changed = ReferenceItemSemantics {
                readable_writeable: ReferenceItemField::Known(changed_text),
                ..semantics.clone()
            };
            assert!(qualified_profile(&definition, &admission, &changed, &requested).is_err());
        }
        Ok(())
    }
    #[test]
    fn write_profile_uses_content_limits_and_refuses_stacks() {
        for maximum in [1, 511, 1023, 1500, 3997, 4000] {
            let (definition, mut admission, semantics, requested) =
                fields("oteryn:item.tibia.i2815", maximum);
            assert!(matches!(
                qualified_profile(&definition, &admission, &semantics, &requested),
                Ok(actual) if actual == maximum
            ));
            admission.stack_class = NativeItemStackClass::StackCapable;
            assert!(qualified_profile(&definition, &admission, &semantics, &requested).is_err());
        }
        for maximum in [0, 4001, u32::MAX] {
            let (definition, admission, semantics, requested) =
                fields("oteryn:item.tibia.i2815", maximum);
            assert!(qualified_profile(&definition, &admission, &semantics, &requested).is_err());
        }
    }

    #[test]
    fn crystal_carried_rewrites_use_pinned_text_limits()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        use crate::content::native_gameplay::test_support::activated_with_loot_tables;

        let world = crate::foundation::WorldId::decode(&crate::bestiary_postgres_harness::id(42))?;
        let (controller, _) = activated_with_loot_tables(world, None);
        let native = controller
            .active()
            .and_then(|active| active.native_gameplay())
            .ok_or("production gameplay activation missing")?;
        let cohorts: &[(u32, &[u32])] = &[
            (64, &[9614]),
            (
                99,
                &[
                    5785, 5799, 5805, 5806, 5807, 8150, 8151, 8156, 8737, 9538, 15276, 21445,
                    31266, 31268,
                ],
            ),
            (149, &[9215, 9216, 9217, 9218, 9219, 9220, 9221, 9222, 9223]),
            (
                199,
                &[
                    4100, 8155, 9206, 9207, 9208, 9209, 9210, 9211, 9212, 9213, 9214, 9224, 19074,
                ],
            ),
            (511, &[347]),
            (
                1023,
                &[
                    173, 174, 175, 176, 177, 178, 179, 401, 635, 636, 2827, 2833, 2835, 2842, 3212,
                    5956, 6386, 6533, 6538, 51977,
                ],
            ),
            (1500, &[27932, 27933, 27934]),
            (3997, &[28572]),
        ];
        for &(limit, ids) in cohorts {
            for id in ids {
                let document = TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: format!("oteryn:item.tibia.i{id}"),
                    revision_ref: "definition-r1".into(),
                };
                let policy = native
                    .mail_text_policy(&document)
                    .map_err(|error| format!("Crystal writable item {id}: {error:?}"))?;
                assert_eq!(policy.write_once_target, None, "{id}");
                let record = native
                    .item_policy(&document.production_key, &document.revision_ref)
                    .ok_or("document profile")?
                    .record();
                assert_eq!(
                    qualified_profile(
                        &record.production_definition,
                        &record.admission,
                        &record.semantics,
                        &document
                    )?,
                    limit,
                    "{id}"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn write_profile_current_production_content_admits_only_qualified_rewrites()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        use crate::content::native_gameplay::test_support::activated_with_loot_tables;
        let world = crate::foundation::WorldId::decode(&crate::bestiary_postgres_harness::id(42))?;
        let (controller, _) = activated_with_loot_tables(world, None);
        let native = controller
            .active()
            .and_then(|active| active.native_gameplay())
            .ok_or("production gameplay activation missing")?;
        // MAIL E09 retains the letter/label limits. SRX-1 additionally admits
        // portable documents; fixed text and Ground-only blackboards stay refused.
        let requested = TypedDefinitionRef {
            family: "Item".into(),
            production_key: "oteryn:item.tibia.i2815".into(),
            revision_ref: "definition-r1".into(),
        };
        native.mail_text_policy(&requested)?;
        for id in [3505, 3507] {
            native.mail_text_policy(&TypedDefinitionRef {
                production_key: format!("oteryn:item.tibia.i{id}"),
                ..requested.clone()
            })?;
        }
        for (id, maximum, target) in [
            (2813, 511, None),
            (2814, 1023, None),
            (2817, 1023, Some(2819)),
            (2818, 1023, Some(2834)),
            (2839, 1023, Some(2824)),
            (7879, 1023, None),
            (8747, 511, Some(8748)),
        ] {
            let document = TypedDefinitionRef {
                production_key: format!("oteryn:item.tibia.i{id}"),
                ..requested.clone()
            };
            let policy = native.mail_text_policy(&document)?;
            assert_eq!(
                policy.write_once_target,
                target.map(|id| TypedDefinitionRef {
                    production_key: format!("oteryn:item.tibia.i{id}"),
                    ..requested.clone()
                })
            );
            let record = native
                .item_policy(&document.production_key, &document.revision_ref)
                .ok_or("document profile")?
                .record();
            assert_eq!(
                qualified_profile(
                    &record.production_definition,
                    &record.admission,
                    &record.semantics,
                    &document
                )?,
                maximum
            );
        }
        for id in [
            637, 639, 641, 2598, 2605, 2816, 2819, 2820, 2821, 2822, 2824, 2825, 2826, 2828, 2829,
            2830, 2831, 2832, 2834, 2837, 3506, 6387, 8117, 15633, 19072, 19073, 21413, 28461,
        ] {
            let other = TypedDefinitionRef {
                production_key: format!("oteryn:item.tibia.i{id}"),
                ..requested.clone()
            };
            assert!(
                matches!(
                    native.mail_text_policy(&other),
                    Err(ItemTextWriteError::NotWritable)
                ),
                "{other:?}"
            );
        }
        for other in [
            TypedDefinitionRef {
                revision_ref: "definition-r2".into(),
                ..requested.clone()
            },
            TypedDefinitionRef {
                family: "Document".into(),
                ..requested
            },
        ] {
            assert!(matches!(
                native.mail_text_policy(&other),
                Err(ItemTextWriteError::NotWritable)
            ));
        }
        Ok(())
    }
}
