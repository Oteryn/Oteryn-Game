//! The defences with an area that no script owns: a heal around the caster, another look for
//! everybody around it and an effect alone. Crystal monsters.cpp:120-210 makes each of them a
//! combat that is not aggressive, so it reaches every creature on its tiles, players and the
//! caster included. All of it stays in memory.

use super::Digest;
use super::malice_heal::area_tiles;
use super::malice_heal::show_on;
use super::*;
use crate::ai_think::profile_schedule::ScheduleList;
use crate::content::ProjectV2AbilityDetails;
use crate::content::ProjectV2AffectsKind;
use crate::content::ProjectV2AuthoringProfileData as Data;
use crate::content::ProjectV2EffectAffects;
use crate::creature_area_heal::AreaHealSource;
use crate::creature_damage_spell::SpellSource;
use crate::foundation::ApplicationFacts;
use crate::foundation::ConditionDefinition;
use crate::foundation::GameSessionId;
use crate::foundation::owner_timer::SemanticTimeMicros;
use crate::gameplay_transport::monster_profile_cycle::source_heals::cast_effect;
use crate::gameplay_transport::monster_profile_cycle::source_heals::only_shows;
use crate::player_lethal::PlayerLethalVitals;
use crate::player_lethal::SourceAppearanceTarget;

/// What a cast does on its tiles.
pub enum Deed {
    Heal(Box<AreaHealSource>),
    Look(Box<ConditionDefinition>),
    Show,
}

/// One creature or player on the tiles of a cast.
#[derive(Clone, Copy)]
pub struct Reached {
    pub actor: ExactActorRef,
    pub session: Option<GameSessionId>,
    pub at: MovementLocalPosition,
}

/// The last think of each caster that was answered, so a turn that starts again repeats nothing.
#[derive(Debug, Default)]
pub struct NativePlainAreas {
    answered: ActorMemoTable<Ref, u64>,
}

impl NativePlainAreas {
    pub(super) async fn execute(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        (room, native): (&QualifiedNativeEntryRoom, &NativeGameplayState),
        map: &mut CurrentMonsterMap<'_, '_>,
        proposals: &[ProfileAbilityProposal],
        now: u64,
    ) {
        use crate::map::boot::BundleCollisionIndexExt;
        let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
            room.movement_cells().index()
        else {
            return;
        };
        for proposal in proposals
            .iter()
            .filter(|proposal| proposal.list == ScheduleList::Defence)
        {
            let Some(details) = details_of(runtime, native, proposal) else {
                continue;
            };
            let Some(sequence) = sequence_of(proposal) else {
                continue;
            };
            if self
                .answered
                .get(proposal.issuer, &proposal.ability)
                .is_some_and(|last| *last >= sequence)
            {
                continue;
            }
            let Some(deed) = deed_of(runtime, native, proposal, details) else {
                continue;
            };
            // A tile that cannot be read refuses this cast, never the turn of the others.
            let Ok(tiles) = area_tiles(runtime, room, map, proposal.issuer, details).await else {
                continue;
            };
            if self
                .answered
                .get(proposal.issuer, &proposal.ability)
                .is_none()
            {
                self.answered.evict_stale_at(proposal.issuer);
                if self.answered.len() >= CREATURE_DEFENCE_MEMOS_PER_CHANNEL_MAX {
                    self.answered
                        .prune(|actor| runtime.contains_live_creature(actor));
                }
                if self.answered.len() >= CREATURE_DEFENCE_MEMOS_PER_CHANNEL_MAX {
                    continue;
                }
            }
            self.answered
                .insert(proposal.issuer, proposal.ability.clone(), sequence);
            match &deed {
                Deed::Heal(source) => {
                    let reached = reached(runtime, &tiles);
                    heal(
                        runtime,
                        states,
                        native,
                        (proposal, source.as_ref()),
                        &reached,
                        now,
                    );
                }
                Deed::Look(look) => {
                    for target in reached(runtime, &tiles) {
                        // One that cannot take it now keeps its own look and stops no other.
                        let _changed =
                            change_look(runtime, states, native, (proposal, look), target, now);
                    }
                }
                Deed::Show => {}
            }
            if let Some(effect) = native
                .creature_records(&caster_key(runtime, proposal.issuer).unwrap_or_default())
                .next()
                .and_then(|row| row.attack_definitions.as_ref())
                .and_then(|closure| cast_effect(&closure.profiles, &proposal.ability))
            {
                show_on(runtime, index.map(), &tiles, effect);
            }
        }
    }
}

fn caster_key(runtime: &ChannelRuntimeV1, actor: ExactActorRef) -> Option<String> {
    let key = runtime.current_live_creature_identity(actor).ok()?;
    Some(std::str::from_utf8(key).ok()?.to_owned())
}

/// The defence of `proposal` when it has an area and its caster casts for itself.
pub fn details_of<'a>(
    runtime: &ChannelRuntimeV1,
    native: &'a NativeGameplayState,
    proposal: &ProfileAbilityProposal,
) -> Option<&'a ProjectV2AbilityDetails> {
    if proposal.target != proposal.issuer
        || !matches!(
            current_source_creature_role(runtime, proposal.issuer),
            Ok(CurrentSourceCreatureRole::Ordinary
                | CurrentSourceCreatureRole::IntrinsicMonsterSummon(_))
        )
    {
        return None;
    }
    let key = std::str::from_utf8(
        runtime
            .current_live_creature_identity(proposal.issuer)
            .ok()?,
    )
    .ok()?;
    let row = native.creature_records(key).next()?;
    let profile = row
        .attack_definitions
        .as_ref()?
        .profiles
        .iter()
        .find(|profile| profile.target == proposal.ability)?;
    let Data::Ability(ability) = &profile.data else {
        return None;
    };
    ability
        .details
        .as_deref()
        .filter(|details| details.area.is_some())
}

pub fn deed_of(
    runtime: &ChannelRuntimeV1,
    native: &NativeGameplayState,
    proposal: &ProfileAbilityProposal,
    details: &ProjectV2AbilityDetails,
) -> Option<Deed> {
    if only_shows(details) {
        return Some(Deed::Show);
    }
    let key = caster_key(runtime, proposal.issuer)?;
    let row = native.creature_records(&key).next()?;
    let caster = &row.profile.target;
    if let Ok(source) =
        AreaHealSource::from_current_native(runtime, native, caster, proposal.entry_index)
    {
        // A heal that also dispels is a script of its own (`malice_heal`).
        return (source.ability == proposal.ability && !source.requires_paralysis_removal())
            .then(|| Deed::Heal(Box::new(source)));
    }
    let closure = row.attack_definitions.as_ref()?;
    let look = SpellSource::from_native_appearance_defense(
        caster,
        proposal.entry_index,
        &closure.records,
        &closure.profiles,
        native.source_digest(),
    )
    .ok()
    .filter(SpellSource::has_appearance_area)?;
    let mut looks = look.current_appearance_conditions(runtime, native).ok()?;
    looks.pop().map(|look| Deed::Look(Box::new(look)))
}

/// The number of the think in `ai-profile:<placement>:<think>:defence:<entry>`.
fn sequence_of(proposal: &ProfileAbilityProposal) -> Option<u64> {
    let mut parts = proposal.occurrence.id().as_str().rsplitn(4, ':');
    let entry = parts.next()?.parse::<usize>().ok()?;
    if entry != proposal.entry_index || parts.next()? != "defence" {
        return None;
    }
    parts.next()?.parse().ok()
}

/// Everybody alive on `tiles`.
fn reached(runtime: &ChannelRuntimeV1, tiles: &[MovementLocalPosition]) -> Vec<Reached> {
    let cells = tiles.iter().map(|at| (at.x, at.y, at.floor));
    let Ok(around) = runtime.positioned_actors_around(cells, false) else {
        return Vec::new();
    };
    around
        .into_iter()
        .map(|(actor, position, session)| Reached {
            actor,
            session,
            at: position.position(),
        })
        .filter(|one| tiles.contains(&one.at))
        .filter(|one| one.session.is_some() || runtime.contains_live_creature(one.actor))
        .collect()
}

/// Whether the heal that `filter` narrows is for `target`.
fn is_for(
    runtime: &ChannelRuntimeV1,
    (filter, caster): (Option<&ProjectV2EffectAffects>, ExactActorRef),
    target: Reached,
) -> bool {
    let Some(filter) = filter else {
        return true;
    };
    if target.session.is_some() || target.actor == caster && !filter.includes_caster {
        return false;
    }
    let Ok(key) = runtime.current_live_creature_identity(target.actor) else {
        return false;
    };
    if filter.excludes_caster_name
        && runtime
            .current_live_creature_identity(caster)
            .is_ok_and(|name| name == key)
        || filter.top_creature_only
            && !matches!(
                runtime.current_top_actor_on_cell(target.at),
                Ok(Some(top)) if top == target.actor
            )
    {
        return false;
    }
    let role = current_source_creature_role(runtime, target.actor);
    match filter.kind {
        ProjectV2AffectsKind::NamedCreatures => filter
            .creatures
            .iter()
            .any(|creature| creature.key.as_bytes() == key),
        ProjectV2AffectsKind::MasterlessMonsters => role.is_ok_and(|role| role.is_ordinary()),
        ProjectV2AffectsKind::NonPlayerSide => matches!(
            role,
            Ok(CurrentSourceCreatureRole::Ordinary
                | CurrentSourceCreatureRole::IntrinsicMonsterSummon(_))
        ),
        ProjectV2AffectsKind::Players | ProjectV2AffectsKind::PlayerSide => false,
    }
}

/// Heals `reached`. A heal of the monster itself draws once for the whole cast; a script draws
/// for each target (Crystal data-crystal/scripts/spells/monster/plagirath_heal.lua:29-41).
pub fn heal(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    native: &NativeGameplayState,
    (proposal, source): (&ProfileAbilityProposal, &AreaHealSource),
    reached: &[Reached],
    now: u64,
) {
    let filter = source.filter.as_ref();
    for target in reached.iter().copied() {
        // The prophet's script heals its caster by itself, whoever else it reaches.
        let own = source.source_load_magnitude.is_some() && target.actor == proposal.issuer;
        if !own && !is_for(runtime, (filter, proposal.issuer), target) {
            continue;
        }
        let drawn_for = filter.is_some().then_some(target.actor);
        let Some(amount) = source
            .source_load_magnitude
            .or_else(|| draw(native, (proposal, source), drawn_for))
        else {
            continue;
        };
        // One target that cannot take it now, such as a dying one, stops no other.
        let _healed = match target.session {
            Some(session) => heal_player(
                runtime,
                states,
                (target.actor, session),
                amount,
                &occurrence_on(proposal, target.actor),
                now,
            ),
            None => heal_creature(runtime, native, target.actor, amount),
        };
    }
}

fn heal_player(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    (actor, session): (ExactActorRef, GameSessionId),
    amount: u64,
    occurrence: &str,
    now: u64,
) -> Option<()> {
    states
        .apply_source_player_heal(
            runtime,
            actor,
            session,
            u32::try_from(amount).ok()?,
            occurrence,
            SemanticTimeMicros::from_micros(now),
        )
        .map(drop)
}

fn heal_creature(
    runtime: &mut ChannelRuntimeV1,
    native: &NativeGameplayState,
    actor: ExactActorRef,
    amount: u64,
) -> Option<()> {
    let key = caster_key(runtime, actor)?;
    let Data::Creature(creature) = &native.creature_records(&key).next()?.profile.data else {
        return None;
    };
    let maximum = creature.health?;
    runtime
        .commit_source_creature_heal_batch(native.source_digest(), &[(actor, key, maximum, amount)])
        .ok()
        .map(drop)
}

/// The name of what `proposal` does to `target`.
fn occurrence_on(proposal: &ProfileAbilityProposal, target: ExactActorRef) -> String {
    format!(
        "{}:target:{}",
        proposal.occurrence.id().as_str(),
        crate::creature_damage_spell::hex(&target.placement_identity())
    )
}

fn draw(
    native: &NativeGameplayState,
    (proposal, source): (&ProfileAbilityProposal, &AreaHealSource),
    target: Option<ExactActorRef>,
) -> Option<u64> {
    let mut hash = Sha256::new()
        .chain_update(b"oteryn:plain-area-heal:v1")
        .chain_update(proposal.occurrence.id().as_str().as_bytes());
    if let Some(target) = target {
        hash = hash.chain_update(target.placement_identity());
    }
    let digest = hash.finalize();
    let mut id = [0; 16];
    id.copy_from_slice(&digest[..16]);
    let roll = deterministic_decision_u64(
        &GameplayDecisionRoot::from_bytes(native.source_digest()),
        DecisionOccurrenceId::from_bytes(id),
        "source_heal_magnitude",
        u64::try_from(proposal.entry_index).ok()?,
    )
    .ok()?;
    u64::try_from(oteryn_gameplay_domain::domain::uniform_draw::uniform_draw(
        roll,
        i64::try_from(source.minimum).ok()?,
        i64::try_from(source.maximum).ok()?,
    ))
    .ok()
}

/// Gives `target` the look of the cast for its duration.
pub fn change_look(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    native: &NativeGameplayState,
    (proposal, look): (&ProfileAbilityProposal, &ConditionDefinition),
    target: Reached,
    now: u64,
) -> Option<()> {
    let (speed, immunities) = match target.session {
        Some(session) => (
            u16::try_from(
                states
                    .get(runtime, target.actor, session)?
                    .owned_base_speed(),
            )
            .ok()?,
            Vec::new(),
        ),
        None => {
            let policy = runtime
                .companion_snapshot(target.actor)
                .ok()?
                .state
                .policy
                .clone();
            (
                u16::try_from(policy.base_speed).ok()?,
                policy.condition_immunities.clone(),
            )
        }
    };
    let digest: [u8; 32] = Sha256::digest(occurrence_on(proposal, target.actor).as_bytes()).into();
    let mut occurrence = [0; 16];
    occurrence.copy_from_slice(&digest[..16]);
    let root = GameplayDecisionRoot::from_bytes(native.source_digest());
    let stamp = runtime.issue_owner_work().ok()?;
    states
        .apply_source_appearance_batch_current(
            runtime,
            stamp,
            proposal.issuer,
            std::slice::from_ref(look),
            &[SourceAppearanceTarget {
                actor: target.actor,
                session: target.session,
                immunities,
                facts: ApplicationFacts {
                    now,
                    base_speed: speed,
                    mana_shield_capacity: 0,
                    target_reentry_protected: false,
                    source_reentry_protected: false,
                    target_is_player: target.session.is_some(),
                    decision_root: &root,
                    occurrence: DecisionOccurrenceId::from_bytes(occurrence),
                },
            }],
        )
        .map(drop)
}
