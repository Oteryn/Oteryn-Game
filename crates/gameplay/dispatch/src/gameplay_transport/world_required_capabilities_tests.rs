#![allow(clippy::unwrap_used)]

use super::super::capabilities::SELECTED_CAPACITY;
use super::*;

// Synthetic graph IDs only: these fixtures assign no production capability numbers.
const REGISTERED: &[u32] = &[10, 20, 30, 40];
const DIAMOND: &[OfferedCapability] = &[
    OfferedCapability {
        id: 40,
        requires: &[],
    },
    OfferedCapability {
        id: 10,
        requires: &[20, 30],
    },
    OfferedCapability {
        id: 30,
        requires: &[40],
    },
    OfferedCapability {
        id: 20,
        requires: &[40],
    },
];

fn error(
    declared: &[u32],
    registered: &[u32],
    offered: &[OfferedCapability],
    floor: &[u32],
) -> BootCapabilityError {
    RequiredCapabilities::for_boot(declared, registered, offered, floor).unwrap_err()
}

#[test]
fn boot_closure_is_transitive_sorted_and_deduplicates_shared_dependencies() {
    let scope = RequiredCapabilities::for_boot(&[10], REGISTERED, DIAMOND, &[20, 40]).unwrap();
    assert_eq!(scope.as_slice(), REGISTERED);
    let selected = scope
        .select_for_session(&[10, 20, 30, 40, 99], &[])
        .unwrap();
    assert_eq!(selected.as_slice(), REGISTERED); // Unknown supported IDs keep CAP-NEG-1 behavior.
}

#[test]
fn every_missing_transitive_requirement_refuses_without_degraded_selection() {
    let scope = RequiredCapabilities::for_boot(&[10], REGISTERED, DIAMOND, &[40]).unwrap();
    for missing in REGISTERED {
        let supported: Vec<_> = REGISTERED
            .iter()
            .copied()
            .filter(|id| id != missing)
            .collect();
        assert_eq!(
            scope.select_for_session(&supported, &[]),
            Err(SessionCapabilityError::MissingSupport(vec![*missing]))
        );
    }
    assert_eq!(
        scope.select_for_session(&[10], &[]),
        Err(SessionCapabilityError::MissingSupport(vec![20, 30, 40]))
    );
}

#[test]
fn floor_cannot_be_omitted_even_with_an_empty_declaration() {
    assert_eq!(
        error(&[], REGISTERED, DIAMOND, &[40]),
        BootCapabilityError::MissingFloor(vec![40])
    );
    assert_eq!(
        error(&[30], REGISTERED, DIAMOND, &[20, 40]),
        BootCapabilityError::MissingFloor(vec![20])
    );
    assert_eq!(
        error(&[], &[10], &[], &[10]),
        BootCapabilityError::Unoffered(10)
    );
    assert_eq!(
        error(&[], REGISTERED, DIAMOND, &[99]),
        BootCapabilityError::Unregistered(99)
    );
    let scope = RequiredCapabilities::for_boot(&[], &[], &[], &[]).unwrap();
    assert!(scope.as_slice().is_empty());
    assert!(
        scope
            .select_for_session(&[], &[])
            .unwrap()
            .as_slice()
            .is_empty()
    );
}

#[test]
fn unknown_closed_gate_duplicate_node_and_cycles_fail_boot() {
    assert_eq!(
        error(&[99], REGISTERED, DIAMOND, &[]),
        BootCapabilityError::Unregistered(99)
    );
    assert_eq!(
        error(
            &[10],
            &[10],
            &[OfferedCapability {
                id: 10,
                requires: &[99]
            }],
            &[]
        ),
        BootCapabilityError::Unregistered(99)
    );
    assert_eq!(
        error(
            &[10],
            &[10, 20],
            &[OfferedCapability {
                id: 10,
                requires: &[20]
            }],
            &[]
        ),
        BootCapabilityError::Unoffered(20)
    );
    assert_eq!(
        error(
            &[10],
            &[10],
            &[
                OfferedCapability {
                    id: 10,
                    requires: &[]
                },
                OfferedCapability {
                    id: 10,
                    requires: &[]
                }
            ],
            &[]
        ),
        BootCapabilityError::DuplicateOffered(10)
    );
    assert_eq!(
        error(
            &[10],
            &[10],
            &[OfferedCapability {
                id: 99,
                requires: &[]
            }],
            &[]
        ),
        BootCapabilityError::Unregistered(99)
    );
    for graph in [
        &[
            OfferedCapability {
                id: 10,
                requires: &[20],
            },
            OfferedCapability {
                id: 20,
                requires: &[10],
            },
        ][..],
        &[OfferedCapability {
            id: 10,
            requires: &[10],
        }][..],
    ] {
        assert_eq!(
            error(&[10], &[10, 20], graph, &[]),
            BootCapabilityError::Cycle(10)
        );
    }
}

#[test]
fn malformed_declared_registry_and_floor_lists_are_not_silently_normalized() {
    for invalid in [&[0][..], &[20, 10], &[10, 10]] {
        assert_eq!(
            error(invalid, REGISTERED, DIAMOND, &[]),
            BootCapabilityError::InvalidDeclaredList
        );
        assert_eq!(
            error(&[10], invalid, DIAMOND, &[]),
            BootCapabilityError::InvalidRegisteredList
        );
        assert_eq!(
            error(&[10], REGISTERED, DIAMOND, invalid),
            BootCapabilityError::InvalidFloorList
        );
    }
}

const fn synthetic_ids() -> [u32; MAX_CAPABILITY_COUNT + 1] {
    let mut ids = [0; MAX_CAPABILITY_COUNT + 1];
    let mut index = 0;
    while index < ids.len() {
        ids[index] = index as u32 + 1;
        index += 1;
    }
    ids
}
static IDS: [u32; MAX_CAPABILITY_COUNT + 1] = synthetic_ids();
fn chain(count: usize) -> Vec<OfferedCapability> {
    (0..count)
        .map(|index| OfferedCapability {
            id: IDS[index],
            requires: if index + 1 < count {
                &IDS[index + 1..index + 2]
            } else {
                &[]
            },
        })
        .collect()
}

#[test]
fn declared_maximum_and_maximum_plus_one_preserve_the_accepted_bound() {
    let mut graph = chain(MAX_DECLARED_REQUIRED_CAPABILITIES + 1);
    for node in &mut graph {
        node.requires = &[];
    }
    assert!(RequiredCapabilities::for_boot(&IDS[..16], &IDS[..17], &graph, &[]).is_ok());
    assert_eq!(
        error(&IDS[..17], &IDS[..17], &graph, &[]),
        BootCapabilityError::DeclaredLimitExceeded
    );
}

#[test]
fn closure_bound_and_existing_selection_capacity_are_not_raised() {
    let graph = chain(MAX_CAPABILITY_COUNT);
    assert_eq!(
        closure(&[1], &IDS, &graph).unwrap().len(),
        MAX_CAPABILITY_COUNT
    );
    assert_eq!(
        error(&[1], &IDS, &chain(MAX_CAPABILITY_COUNT + 1), &[]),
        BootCapabilityError::ClosureLimitExceeded
    );
    assert!(RequiredCapabilities::for_boot(&[1], &IDS, &chain(SELECTED_CAPACITY), &[]).is_ok());
    assert_eq!(
        error(&[1], &IDS, &chain(SELECTED_CAPACITY + 1), &[]),
        BootCapabilityError::SelectionUnavailable
    );
}

#[test]
fn profile_closure_is_checked_per_session_without_changing_the_boot_set() {
    let scope = RequiredCapabilities::for_boot(&[40], REGISTERED, DIAMOND, &[40]).unwrap();
    assert_eq!(scope.as_slice(), &[40]);
    // Preserve optional CAP-NEG-1 intersection/pruning outside the forced set.
    assert_eq!(
        scope.select_for_session(&[30, 40], &[]).unwrap().as_slice(),
        &[30, 40]
    );
    assert_eq!(
        scope.select_for_session(&[10, 40], &[]).unwrap().as_slice(),
        &[40]
    );
    assert_eq!(
        scope.select_for_session(&[40], &[10]),
        Err(SessionCapabilityError::MissingSupport(vec![10, 20, 30]))
    );
    assert_eq!(
        scope
            .select_for_session(REGISTERED, &[10])
            .unwrap()
            .as_slice(),
        REGISTERED
    );
    assert_eq!(scope.as_slice(), &[40]);
    assert_eq!(
        scope.select_for_session(REGISTERED, &[99]),
        Err(SessionCapabilityError::InvalidProfile(
            BootCapabilityError::Unregistered(99)
        ))
    );
}

#[test]
fn invalid_profile_graph_or_noncanonical_support_is_refused() {
    let graph = &[
        OfferedCapability {
            id: 10,
            requires: &[20],
        },
        OfferedCapability {
            id: 20,
            requires: &[10],
        },
        OfferedCapability {
            id: 40,
            requires: &[],
        },
    ];
    let scope = RequiredCapabilities::for_boot(&[40], REGISTERED, graph, &[40]).unwrap();
    assert_eq!(
        scope.select_for_session(REGISTERED, &[10]),
        Err(SessionCapabilityError::InvalidProfile(
            BootCapabilityError::Cycle(10)
        ))
    );
    for invalid in [
        &[0][..],
        &[20, 10],
        &[10, 10],
        &IDS[..MAX_CAPABILITY_COUNT + 1],
    ] {
        assert_eq!(
            scope.select_for_session(invalid, &[]),
            Err(SessionCapabilityError::InvalidSupportList)
        );
        assert_eq!(
            scope.select_for_session(REGISTERED, invalid),
            Err(SessionCapabilityError::InvalidProfileList)
        );
    }
}

#[test]
fn session_selection_capacity_and_union_limit_fail_closed() {
    let mut graph = chain(SELECTED_CAPACITY + 1);
    for node in &mut graph {
        node.requires = &[];
    }
    let scope = RequiredCapabilities::for_boot(&[1], &IDS, &graph, &[]).unwrap();
    assert_eq!(
        scope.select_for_session(&IDS[..SELECTED_CAPACITY + 1], &[]),
        Err(SessionCapabilityError::SelectionUnavailable)
    );
    let mut graph = chain(MAX_CAPABILITY_COUNT + 1);
    graph[0].requires = &[];
    let scope = RequiredCapabilities::for_boot(&[1], &IDS, &graph, &[]).unwrap();
    assert_eq!(
        scope.select_for_session(&IDS[..MAX_CAPABILITY_COUNT], &[2]),
        Err(SessionCapabilityError::RequiredLimitExceeded)
    );
}

fn channel_scope(world: u8, channel: u8) -> RuntimeScopeRefV1 {
    fn id(last: u8) -> [u8; 16] {
        let mut bytes = [0; 16];
        bytes[6] = 0x70;
        bytes[8] = 0x80;
        bytes[15] = last;
        bytes
    }
    RuntimeScopeRefV1::channel(
        crate::foundation::WorldId::decode(&id(world)).unwrap(),
        crate::foundation::ChannelId::decode(&id(channel)).unwrap(),
    )
}

#[test]
fn real_scope_offer_enforces_the_registered_d1083_floor() {
    use super::super::capabilities::{
        BUNDLE_WORLD_OFFERED_CAPABILITIES, PRODUCTION_OFFERED_CAPABILITIES,
    };
    let scope = channel_scope(1, 2);
    assert_eq!(
        BoundRequiredCapabilities::for_channel_boot(
            &[],
            scope,
            7,
            "policy-7",
            BUNDLE_WORLD_OFFERED_CAPABILITIES
        )
        .unwrap_err(),
        BootCapabilityError::MissingFloor(vec![11, 18, 30]),
    );
    let required = BoundRequiredCapabilities::for_channel_boot(
        &[11, 18, 30],
        scope,
        7,
        "policy-7",
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
    )
    .unwrap();
    assert_eq!(required.required.as_slice(), &[4, 6, 11, 15, 18, 30]);
    // A bundle policy that still omits map USE fails closed after CRAFT-1 opens its offer.
    assert_eq!(
        BoundRequiredCapabilities::for_channel_boot(
            &[18, 30],
            scope,
            7,
            "policy-7",
            BUNDLE_WORLD_OFFERED_CAPABILITIES,
        )
        .unwrap_err(),
        BootCapabilityError::MissingFloor(vec![11])
    );
    // Omitting the newly offered field floor member still refuses boot.
    assert_eq!(
        BoundRequiredCapabilities::for_channel_boot(
            &[11, 18],
            scope,
            7,
            "policy-7",
            BUNDLE_WORLD_OFFERED_CAPABILITIES,
        )
        .unwrap_err(),
        BootCapabilityError::MissingFloor(vec![30])
    );
    // MAP_STATE_V1 stays unoffered. FIELDOFFER opens WORLD_SPATIAL_FIELDS for bundle
    // Worlds, so 30 joins their mandatory floor; the fallback still refuses it.
    let registry = build_registry().unwrap();
    for (id, name) in [(29, "MAP_STATE_V1"), (30, "WORLD_SPATIAL_FIELDS")] {
        let row = registry.rows.iter().find(|row| row.id == id).unwrap();
        assert_eq!(
            (row.name.as_str(), row.requires.as_slice()),
            (name, &[6][..])
        );
        for offered in [
            BUNDLE_WORLD_OFFERED_CAPABILITIES,
            PRODUCTION_OFFERED_CAPABILITIES,
        ] {
            if id == 30 && offered == BUNDLE_WORLD_OFFERED_CAPABILITIES {
                assert!(offered.iter().any(|node| node.id == id));
                let required = BoundRequiredCapabilities::for_channel_boot(
                    &[11, id],
                    scope,
                    7,
                    "policy-7",
                    offered,
                )
                .unwrap();
                assert_eq!(required.effective(), &[4, 6, 11, 15, 18, 30]);
                continue;
            }
            assert!(offered.iter().all(|node| node.id != id));
            assert_eq!(
                BoundRequiredCapabilities::for_channel_boot(&[id], scope, 7, "policy-7", offered)
                    .unwrap_err(),
                BootCapabilityError::Unoffered(id)
            );
        }
    }
    assert_eq!(
        build_floor(&registry.rows, BUNDLE_WORLD_OFFERED_CAPABILITIES).unwrap(),
        [11, 18, 30]
    );
    assert!(
        BoundRequiredCapabilities::for_channel_boot(
            &[],
            scope,
            7,
            "policy-7",
            PRODUCTION_OFFERED_CAPABILITIES
        )
        .is_ok()
    );
}

#[test]
fn invalid_weather_documents_leave_capability_26_unoffered_and_a_required_26_refuses_boot() {
    use super::super::capabilities::PRODUCTION_OFFERED_CAPABILITIES;
    const WEATHER: u32 = oteryn_protocol_oteryn::world_weather::CAPABILITY_WORLD_WEATHER_V1;
    // Invalid documents: the loader fails, so no source is bound.
    let index = include_str!("../../../../../content/weather/index.json");
    let areas = include_str!("../../../../../content/weather/areas.json");
    assert!(crate::world_weather::WorldWeatherSource::from_json(index, "{}", areas).is_err());
    let scope = channel_scope(1, 2);
    for bundle in [false, true] {
        let bound = offered_for_scope_with(bundle, None, true);
        let unbound = offered_for_scope_with(bundle, None, false);
        assert!(bound.iter().any(|node| node.id == WEATHER));
        assert!(unbound.iter().all(|node| node.id != WEATHER));
        assert_eq!(unbound.len() + 1, bound.len());
        // The unbound set is built once and shared.
        assert!(std::ptr::eq(
            unbound,
            offered_for_scope_with(bundle, None, false)
        ));
        let floor: &[u32] = if bundle { &[11, 18, 30] } else { &[] };
        let mut declared: Vec<u32> = floor.iter().copied().chain([WEATHER]).collect();
        declared.sort_unstable();
        // A required 26 with no source refuses boot; with a bound source it binds 26 and 6.
        assert_eq!(
            BoundRequiredCapabilities::for_channel_boot(&declared, scope, 7, "policy-7", unbound)
                .unwrap_err(),
            BootCapabilityError::Unoffered(WEATHER)
        );
        let required =
            BoundRequiredCapabilities::for_channel_boot(&declared, scope, 7, "policy-7", bound)
                .unwrap();
        assert!(required.effective().contains(&WEATHER));
        assert!(required.effective().contains(&6));
        // Without the requirement an unbound World still boots, and a session never gets 26.
        let plain =
            BoundRequiredCapabilities::for_channel_boot(floor, scope, 7, "policy-7", unbound)
                .unwrap();
        let supported: &[u32] = if bundle {
            &[4, 6, 11, 15, 18, WEATHER, 30]
        } else {
            &[6, WEATHER]
        };
        let session = plain.authenticate_support(supported).unwrap();
        assert!(!session.selected().contains(WEATHER));
        assert!(session.selected().contains(6));
    }
    // This scope cannot offer features that require native World gameplay.
    let offers = offered_for_scope_with(true, None, true);
    const SELF_ORIGIN: u32 = oteryn_protocol_oteryn::actor_spell::CAPABILITY_SPELL_SELF_ORIGIN_V1;
    assert!(
        super::super::capabilities::BUNDLE_WORLD_UNTIMED_OFFERED_CAPABILITIES
            .iter()
            .any(|row| row.id == SELF_ORIGIN)
    );
    for native_only in [608, SELF_ORIGIN] {
        assert!(!offers.iter().any(|row| row.id == native_only));
    }
    assert_eq!(
        offered_for_scope_with(true, None, true),
        without_native_offers(
            super::super::capabilities::BUNDLE_WORLD_UNTIMED_OFFERED_CAPABILITIES
        )
    );
    assert_eq!(
        offered_for_scope(true, None),
        without_native_offers(
            super::super::capabilities::BUNDLE_WORLD_UNTIMED_OFFERED_CAPABILITIES
        )
    );
    assert_eq!(
        offered_for_scope_with(false, None, true),
        without_native_offers(PRODUCTION_OFFERED_CAPABILITIES)
    );
}

#[test]
fn real_required_members_are_forced_and_each_missing_member_refuses() {
    let required = BoundRequiredCapabilities::for_channel_boot(
        &[11, 18, 30],
        channel_scope(1, 2),
        7,
        "policy-7",
        super::super::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
    )
    .unwrap();
    assert_eq!(required.effective(), &[4, 6, 11, 15, 18, 30]);
    for missing in [4, 6, 11, 15, 18, 30] {
        let support: Vec<_> = [4, 6, 11, 15, 18, 30]
            .into_iter()
            .filter(|id| *id != missing)
            .collect();
        assert!(
            matches!(required.authenticate_support(&support), Err(SessionCapabilityError::MissingSupport(ids)) if ids == [missing])
        );
        assert!(
            matches!(required.authenticate_resume_support(&support, SelectedCapabilities::NONE), Err(SessionCapabilityError::MissingSupport(ids)) if ids == [missing])
        );
    }
    assert_eq!(
        required
            .authenticate_support(&[4, 6, 11, 15, 18, 30])
            .unwrap()
            .selected()
            .as_slice(),
        &[4, 6, 11, 15, 18, 30]
    );
    // Required additions get a replacement baseline; optional negotiation never widens a resume.
    assert_eq!(
        required
            .authenticate_resume_support(&[3, 4, 6, 7, 11, 15, 18, 30], SelectedCapabilities::NONE)
            .unwrap()
            .selected()
            .as_slice(),
        &[4, 6, 11, 15, 18, 30]
    );
}

#[test]
fn independently_current_binding_is_required_by_the_durable_callback() {
    let scope = channel_scope(1, 2);
    let required = BoundRequiredCapabilities::for_channel_boot(
        &[11, 18, 30],
        scope,
        7,
        "policy-7",
        super::super::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
    )
    .unwrap();
    let authenticated = required
        .authenticate_support(&[4, 6, 11, 15, 18, 30])
        .unwrap();
    let check = authenticated.current_check();
    assert!(check(scope, 7, "policy-7"));
    for (current, generation, policy) in [
        (channel_scope(3, 2), 7, "policy-7"),
        (channel_scope(1, 3), 7, "policy-7"),
        (scope, 6, "policy-7"),
        (scope, 8, "policy-7"),
        (scope, 7, "policy-8"),
    ] {
        assert!(!check(current, generation, policy));
        assert_eq!(
            authenticated.revalidate(current, generation, policy),
            Err(SessionCapabilityError::StaleScopeBinding)
        );
    }
}

#[test]
fn a_floor_name_missing_from_the_build_registry_fails_boot_closed() {
    let registry = build_registry().unwrap();
    let offered = super::super::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES;
    for missing in MANDATORY_FLOOR_NAMES {
        let rows: Vec<_> = registry
            .rows
            .iter()
            .filter(|row| row.name != missing)
            .map(|row| RegistryCapability {
                id: row.id,
                name: row.name.clone(),
                requires: row.requires.clone(),
            })
            .collect();
        assert_eq!(
            build_floor(&rows, offered),
            Err(BootCapabilityError::InvalidFloorList),
            "{missing}"
        );
    }
    // Every floor name is registered in this build: 18, 30 and 11.
    let mut ids: Vec<_> = MANDATORY_FLOOR_NAMES
        .iter()
        .map(|name| {
            registry
                .rows
                .iter()
                .find(|row| row.name == *name)
                .unwrap()
                .id
        })
        .collect();
    ids.sort_unstable();
    assert_eq!(ids, [11, 18, 30]);
}

#[test]
fn the_declared_limit_is_registered_and_applies_before_closure() {
    let registry: serde_json::Value =
        serde_json::from_str(oteryn_protocol_oteryn::RESOURCE_LIMITS_REGISTRY_JSON).unwrap();
    let rows: Vec<_> = registry["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["id"] == "ADMIT0-RL-01")
        .collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0]["hard_maximum"].as_u64(),
        Some(MAX_DECLARED_REQUIRED_CAPABILITIES as u64)
    );
    assert_eq!(rows[0]["configurable_range"]["minimum"].as_u64(), Some(0));
    assert_eq!(
        rows[0]["configurable_range"]["maximum"].as_u64(),
        Some(MAX_DECLARED_REQUIRED_CAPABILITIES as u64)
    );
    // The bound is on the declaration itself, before any registry lookup or closure.
    let over_bound: Vec<u32> = (1..=17).collect();
    assert_eq!(
        validate_declared(&over_bound),
        Err(BootCapabilityError::DeclaredLimitExceeded)
    );
}

/// ADMIT0 §4 transfers: no wire satisfies the lifting conditions yet, so every transfer into a
/// Channel scope stays refused. The only such transfer on main is the House exit (and its
/// §4.3 fallback), refused before any handoff is prepared.
#[test]
fn every_transfer_into_a_channel_scope_stays_refused() {
    assert!(matches!(
        crate::house_scope::exit_into_channel(),
        Err(crate::house_scope::HouseHandoffError::ExitNotAdmitted)
    ));
}

#[test]
fn missing_native_gameplay_withholds_entity_names_and_required_v2_refuses_boot() {
    for bundle in [false, true] {
        for weather in [false, true] {
            let offered = offered_for_scope_with(bundle, None, weather);
            assert!(offered.iter().all(|cap| cap.id != 286));
            assert!(std::ptr::eq(
                offered,
                offered_for_scope_with(bundle, None, weather)
            ));
            let declared: &[u32] = if bundle { &[11, 18, 30, 286] } else { &[286] };
            assert_eq!(
                BoundRequiredCapabilities::for_channel_boot(
                    declared,
                    channel_scope(1, 2),
                    7,
                    "policy-7",
                    offered,
                )
                .unwrap_err(),
                BootCapabilityError::Unoffered(286),
            );
            assert_eq!(
                SelectedCapabilities::select(offered, &[6, 286])
                    .unwrap()
                    .as_slice(),
                &[6]
            );
        }
    }
}
