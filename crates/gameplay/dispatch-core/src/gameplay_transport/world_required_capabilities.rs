//! Core part of `gameplay_transport::world_required_capabilities`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::capabilities::OfferedCapability;
use super::capabilities::SelectedCapabilities;
use crate::foundation::RuntimeScopeRefV1;
use oteryn_protocol_oteryn::MAX_CAPABILITY_COUNT;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::OnceLock;

/// ADMIT0-RL-01 (§3.1), registered in RESOURCE_LIMITS_REGISTRY.json.
pub const MAX_DECLARED_REQUIRED_CAPABILITIES: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BootCapabilityError {
    InvalidDeclaredList,
    DeclaredLimitExceeded,
    InvalidRegisteredList,
    InvalidFloorList,
    DuplicateOffered(u32),
    Unregistered(u32),
    Unoffered(u32),
    Cycle(u32),
    ClosureLimitExceeded,
    MissingFloor(Vec<u32>),
    /// The existing negotiated-selection representation cannot hold the requirements.
    SelectionUnavailable,
    InvalidBuildRegistry,
    OfferRegistryMismatch(u32),
    InvalidScopeBinding,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionCapabilityError {
    InvalidSupportList,
    InvalidProfileList,
    InvalidProfile(BootCapabilityError),
    RequiredLimitExceeded,
    MissingSupport(Vec<u32>),
    SelectionUnavailable,
    StaleScopeBinding,
}

#[derive(serde::Deserialize)]
pub struct RegistryCapability {
    pub id: u32,
    pub name: String,
    #[serde(default)]
    pub requires: Vec<u32>,
}

#[derive(serde::Deserialize)]
pub struct RegistryDocument {
    pub capabilities: Vec<RegistryCapability>,
}

pub struct BuildRegistry {
    pub ids: Vec<u32>,
    pub rows: Vec<RegistryCapability>,
}

pub fn build_registry() -> Result<&'static BuildRegistry, BootCapabilityError> {
    static REGISTRY: OnceLock<Result<BuildRegistry, BootCapabilityError>> = OnceLock::new();
    REGISTRY
        .get_or_init(|| {
            let document: RegistryDocument =
                serde_json::from_str(oteryn_protocol_oteryn::PROTOCOL_OTERYN_V1_REGISTRY_JSON)
                    .map_err(|_| BootCapabilityError::InvalidBuildRegistry)?;
            let ids: Vec<_> = document.capabilities.iter().map(|row| row.id).collect();
            let names: BTreeSet<_> = document.capabilities.iter().map(|row| &row.name).collect();
            if !canonical(&ids)
                || names.len() != ids.len()
                || document.capabilities.iter().any(|row| {
                    !canonical(&row.requires)
                        || row.requires.iter().any(|id| ids.binary_search(id).is_err())
                })
            {
                return Err(BootCapabilityError::InvalidBuildRegistry);
            }
            Ok(BuildRegistry {
                ids,
                rows: document.capabilities,
            })
        })
        .as_ref()
        .map_err(Clone::clone)
}

/// Shape/registration only; offer gates and the mandatory floor are checked at boot.
pub fn validate_declared(ids: &[u32]) -> Result<(), BootCapabilityError> {
    if ids.len() > MAX_DECLARED_REQUIRED_CAPABILITIES {
        return Err(BootCapabilityError::DeclaredLimitExceeded);
    }
    if !canonical(ids) {
        return Err(BootCapabilityError::InvalidDeclaredList);
    }
    let registry = build_registry()?;
    for id in ids {
        if registry.ids.binary_search(id).is_err() {
            return Err(BootCapabilityError::Unregistered(*id));
        }
    }
    Ok(())
}

/// ADMIT0 §3.2 mandatory floor, by registry name. D1083: 18 WORLD_MAP_VIEW_V1 is the accepted
/// map successor (29 MAP_STATE_V1 is registered by D1442 only so its name is never reused, and
/// is never offered). D1442 registers 30 WORLD_SPATIAL_FIELDS.
pub const MANDATORY_FLOOR_NAMES: [&str; 3] = [
    "WORLD_MAP_VIEW_V1",
    "WORLD_SPATIAL_FIELDS",
    "WORLD_INTERACTION_V1",
];

fn offered_named(
    rows: &[RegistryCapability],
    offered: &[OfferedCapability],
    names: &[&str],
) -> Vec<u32> {
    rows.iter()
        .filter(|row| {
            names.contains(&row.name.as_str()) && offered.iter().any(|node| node.id == row.id)
        })
        .map(|row| row.id)
        .collect()
}

/// Build-floor adapter (D1442): the floor is every mandatory name that is registered AND
/// offered by this scope's real offer, so a closed offer gate contributes nothing yet and its
/// opening adds it automatically. A floor name absent from the build registry fails boot
/// closed: the floor is never silently shrunk by a renamed or missing registry row.
pub fn build_floor(
    rows: &[RegistryCapability],
    offered: &[OfferedCapability],
) -> Result<Vec<u32>, BootCapabilityError> {
    if MANDATORY_FLOOR_NAMES
        .iter()
        .any(|name| !rows.iter().any(|row| row.name == *name))
    {
        return Err(BootCapabilityError::InvalidFloorList);
    }
    Ok(offered_named(rows, offered, &MANDATORY_FLOOR_NAMES))
}

/// The immutable requirements actually validated before this generation publishes readiness.
#[derive(Debug)]
pub struct BoundRequiredCapabilities {
    pub required: RequiredCapabilities<'static>,
    pub scope: RuntimeScopeRefV1,
    pub generation: u64,
    world_policy_revision: String,
    native_profile: Vec<u32>,
}

impl BoundRequiredCapabilities {
    /// The boot-validated, sorted dependency closure for this Channel binding.
    /// This excludes optional session selection and client-profile additions.
    /// Callers must independently resolve current scope/generation/policy and use
    /// `matches_current`; this immutable snapshot grants no current authority.
    pub fn effective(&self) -> &[u32] {
        &self.required.effective
    }

    pub fn matches_current(&self, scope: RuntimeScopeRefV1, generation: u64, policy: &str) -> bool {
        self.scope == scope && self.generation == generation && self.world_policy_revision == policy
    }

    /// Bind the already validated dependency closure to the independently
    /// assigned Instance. The caller has read its current runtime guard; this
    /// immutable value grants no readiness, admission or recovery authority.
    pub fn for_activity_runtime(
        &self,
        scope: RuntimeScopeRefV1,
        generation: u64,
        policy: &str,
    ) -> Result<Arc<Self>, BootCapabilityError> {
        if !matches!(scope,RuntimeScopeRefV1::Instance{instance_id,..} if instance_id != [0;16])
            || generation == 0
            || scope.world_id() != self.scope.world_id()
            || policy != self.world_policy_revision
        {
            return Err(BootCapabilityError::InvalidScopeBinding);
        }
        Ok(Arc::new(Self {
            required: RequiredCapabilities {
                effective: self.required.effective.clone(),
                registered: self.required.registered,
                offered: self.required.offered,
            },
            scope,
            generation,
            world_policy_revision: policy.into(),
            native_profile: self.native_profile.clone(),
        }))
    }

    pub fn for_channel_boot(
        declared: &[u32],
        scope: RuntimeScopeRefV1,
        generation: u64,
        world_policy_revision: &str,
        offered: &'static [OfferedCapability],
    ) -> Result<Arc<Self>, BootCapabilityError> {
        validate_declared(declared)?;
        if !matches!(scope, RuntimeScopeRefV1::Channel { .. })
            || generation == 0
            || world_policy_revision.is_empty()
        {
            return Err(BootCapabilityError::InvalidScopeBinding);
        }
        let registry = build_registry()?;
        for node in offered {
            let Some(row) = registry.rows.iter().find(|row| row.id == node.id) else {
                return Err(BootCapabilityError::Unregistered(node.id));
            };
            if row.requires != node.requires {
                return Err(BootCapabilityError::OfferRegistryMismatch(node.id));
            }
        }
        let floor = build_floor(&registry.rows, offered)?;
        let native_profile = offered_named(
            &registry.rows,
            offered,
            &["CLIENT_INTEGRITY_V1", "INPUT_TELEMETRY_V1"],
        );
        let required = RequiredCapabilities::for_boot(declared, &registry.ids, offered, &floor)?;
        Ok(Arc::new(Self {
            required,
            scope,
            generation,
            world_policy_revision: world_policy_revision.into(),
            native_profile,
        }))
    }

    /// Call only after grant authentication and safe current ownership/world classification.
    pub fn authenticate_support(
        self: &Arc<Self>,
        supported: &[u32],
    ) -> Result<AuthenticatedSessionCapabilities, SessionCapabilityError> {
        let selected = self
            .required
            .select_for_session(supported, &self.native_profile)?;
        Ok(AuthenticatedSessionCapabilities {
            requirements: self.clone(),
            supported: supported.to_vec(),
            selected,
        })
    }

    /// A resume forces the current requirements but retains optional selection
    /// semantics: newly advertised optional capabilities do not widen the session.
    /// Missing predecessor support still follows the legacy owner path, separately.
    pub fn authenticate_resume_support(
        self: &Arc<Self>,
        supported: &[u32],
        predecessor: SelectedCapabilities,
    ) -> Result<AuthenticatedSessionCapabilities, SessionCapabilityError> {
        // Validate the full wire support before filtering it (duplicates/oversize
        // evidence must not become valid merely because an optional ID is dropped).
        self.required
            .select_for_session(supported, &self.native_profile)?;
        let profile = closure(
            &self.native_profile,
            self.required.registered,
            self.required.offered,
        )
        .map_err(SessionCapabilityError::InvalidProfile)?;
        let forced: BTreeSet<_> = self.effective().iter().copied().chain(profile).collect();
        let supported: Vec<_> = supported
            .iter()
            .copied()
            .filter(|id| predecessor.contains(*id) || forced.contains(id))
            .collect();
        self.authenticate_support(&supported)
    }
}

/// Support and selection are data. Every mutation must additionally match the
/// independently resolved current scope/generation/policy through `revalidate`.
#[derive(Clone)]
pub struct AuthenticatedSessionCapabilities {
    requirements: Arc<BoundRequiredCapabilities>,
    pub supported: Vec<u32>,
    pub selected: SelectedCapabilities,
}

impl AuthenticatedSessionCapabilities {
    pub fn selected(&self) -> SelectedCapabilities {
        self.selected
    }

    pub fn revalidate(
        &self,
        scope: RuntimeScopeRefV1,
        generation: u64,
        world_policy_revision: &str,
    ) -> Result<SelectedCapabilities, SessionCapabilityError> {
        let bound = &self.requirements;
        if !bound.matches_current(scope, generation, world_policy_revision) {
            return Err(SessionCapabilityError::StaleScopeBinding);
        }
        bound
            .required
            .select_for_session(&self.supported, &bound.native_profile)
    }

    pub fn current_check(&self) -> crate::durability::fresh_admission::CurrentCapabilityCheck {
        let support = self.clone();
        Arc::new(move |scope, generation, policy| {
            support.revalidate(scope, generation, policy).is_ok()
        })
    }
}

/// Immutable boot result, borrowing the same build catalogue for every session check.
/// This carries no World/Channel identity, owner fence, authenticated session or nonce.
#[derive(Debug)]
pub struct RequiredCapabilities<'a> {
    pub effective: Vec<u32>,
    pub registered: &'a [u32],
    pub offered: &'a [OfferedCapability],
}

fn canonical(ids: &[u32]) -> bool {
    ids.first().is_none_or(|id| *id != 0) && ids.windows(2).all(|pair| pair[0] < pair[1])
}

fn offered_node<'a>(
    id: u32,
    registered: &[u32],
    offered: &'a [OfferedCapability],
) -> Result<&'a OfferedCapability, BootCapabilityError> {
    if registered.binary_search(&id).is_err() {
        return Err(BootCapabilityError::Unregistered(id));
    }
    offered
        .iter()
        .find(|node| node.id == id)
        .ok_or(BootCapabilityError::Unoffered(id))
}

fn visit(
    id: u32,
    registered: &[u32],
    offered: &[OfferedCapability],
    active: &mut BTreeSet<u32>,
    complete: &mut BTreeSet<u32>,
) -> Result<(), BootCapabilityError> {
    if complete.contains(&id) {
        return Ok(());
    }
    if active.contains(&id) {
        return Err(BootCapabilityError::Cycle(id));
    }
    let node = offered_node(id, registered, offered)?;
    active.insert(id);
    // Bounds both the closure and recursion depth before visiting another dependency.
    if active.len() + complete.len() > MAX_CAPABILITY_COUNT {
        return Err(BootCapabilityError::ClosureLimitExceeded);
    }
    for dependency in node.requires {
        visit(*dependency, registered, offered, active, complete)?;
    }
    active.remove(&id);
    complete.insert(id);
    Ok(())
}

pub fn closure(
    roots: &[u32],
    registered: &[u32],
    offered: &[OfferedCapability],
) -> Result<Vec<u32>, BootCapabilityError> {
    let mut active = BTreeSet::new();
    let mut complete = BTreeSet::new();
    for id in roots {
        visit(*id, registered, offered, &mut active, &mut complete)?;
    }
    Ok(complete.into_iter().collect())
}

impl<'a> RequiredCapabilities<'a> {
    /// All three catalogue/floor arguments require a trusted build adapter at the CP slot.
    /// An explicit empty floor is valid only when that build offers no floor member.
    pub fn for_boot(
        declared: &[u32],
        registered: &'a [u32],
        offered: &'a [OfferedCapability],
        build_floor: &[u32],
    ) -> Result<Self, BootCapabilityError> {
        if declared.len() > MAX_DECLARED_REQUIRED_CAPABILITIES {
            return Err(BootCapabilityError::DeclaredLimitExceeded);
        }
        if !canonical(declared) {
            return Err(BootCapabilityError::InvalidDeclaredList);
        }
        if !canonical(registered) {
            return Err(BootCapabilityError::InvalidRegisteredList);
        }
        if !canonical(build_floor) || build_floor.len() > MAX_CAPABILITY_COUNT {
            return Err(BootCapabilityError::InvalidFloorList);
        }
        let mut offered_ids = BTreeSet::new();
        for node in offered {
            if registered.binary_search(&node.id).is_err() {
                return Err(BootCapabilityError::Unregistered(node.id));
            }
            if !offered_ids.insert(node.id) {
                return Err(BootCapabilityError::DuplicateOffered(node.id));
            }
        }
        let effective = closure(declared, registered, offered)?;
        for id in build_floor {
            offered_node(*id, registered, offered)?;
        }
        let missing: Vec<_> = build_floor
            .iter()
            .copied()
            .filter(|id| effective.binary_search(id).is_err())
            .collect();
        if !missing.is_empty() {
            return Err(BootCapabilityError::MissingFloor(missing));
        }
        // Reuse CAP-NEG-1 rather than duplicate negotiation or raise its capacity.
        if SelectedCapabilities::select(offered, &effective)
            .is_none_or(|selected| effective.iter().any(|id| !selected.contains(*id)))
        {
            return Err(BootCapabilityError::SelectionUnavailable);
        }
        Ok(Self {
            effective,
            registered,
            offered,
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn as_slice(&self) -> &[u32] {
        &self.effective
    }

    /// The future authenticated caller supplies the trusted transport-profile roots.
    /// Profile requirements do not change the channel's boot set. Missing IDs are
    /// internal results and must never be correlated to a client before authentication.
    pub fn select_for_session(
        &self,
        supported: &[u32],
        profile_required: &[u32],
    ) -> Result<SelectedCapabilities, SessionCapabilityError> {
        if !canonical(supported) || supported.len() > MAX_CAPABILITY_COUNT {
            return Err(SessionCapabilityError::InvalidSupportList);
        }
        if !canonical(profile_required) || profile_required.len() > MAX_CAPABILITY_COUNT {
            return Err(SessionCapabilityError::InvalidProfileList);
        }
        let profile = closure(profile_required, self.registered, self.offered)
            .map_err(SessionCapabilityError::InvalidProfile)?;
        let required: BTreeSet<_> = self.effective.iter().copied().chain(profile).collect();
        if required.len() > MAX_CAPABILITY_COUNT {
            return Err(SessionCapabilityError::RequiredLimitExceeded);
        }
        let missing: Vec<_> = required
            .iter()
            .copied()
            .filter(|id| supported.binary_search(id).is_err())
            .collect();
        if !missing.is_empty() {
            return Err(SessionCapabilityError::MissingSupport(missing));
        }
        let selected = SelectedCapabilities::select(self.offered, supported)
            .ok_or(SessionCapabilityError::SelectionUnavailable)?;
        if required.iter().any(|id| !selected.contains(*id)) {
            return Err(SessionCapabilityError::SelectionUnavailable);
        }
        Ok(selected)
    }
}
