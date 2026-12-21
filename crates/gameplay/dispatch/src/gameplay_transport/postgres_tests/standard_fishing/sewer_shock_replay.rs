use super::{TestResult, UseDisposition, exchange};
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_gameplay_foundation::foundation::condition::TemporaryDisplayedAppearance;

use crate::durability::item_transfer::CurrentCharacterItemFence;
use oteryn_gameplay_domain::domain::appearance::AppearanceSelection;

type Outfit = AppearanceSelection<String>;
pub(super) struct BeforeShock {
    health: u32,
    effect_cursor: u64,
    outfit: Option<Outfit>,
}

pub(super) async fn prepare(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    native: &crate::content::native_gameplay::NativeGameplayState,
    actor: ExactActorRef,
    fence: CurrentCharacterItemFence,
    prior_outfit: bool,
) -> TestResult<BeforeShock> {
    use crate::foundation::{CharacterId, CharacterLease};
    let session = fence.game_session_id;
    let mut runtime = owner.runtime.lock().await;
    runtime
        .bind_attacker_lease(
            actor,
            session,
            CharacterLease::new(
                CharacterId::decode(fence.character_id.as_bytes()).map_err(super::debug)?,
                fence.character_lease_generation,
            )
            .map_err(super::debug)?,
        )
        .map_err(super::debug)?;
    let mut states = owner.states.spell_states.lock().await;
    let player = states
        .get_mut(&runtime, actor, session)
        .ok_or("before shock")?;
    let outfit = if prior_outfit {
        let appearance = native
            .spell_appearances()
            .and_then(|index| index.for_creature("oteryn:creature.rat", "definition-r1"))
            .ok_or("qualified rat outfit")?;
        let selection = appearance.selection();
        crate::spell::actor_conditions::apply_appearance(
            player,
            selection.clone(),
            appearance.look_type(),
            60_000,
            owner.owner_now().get() / 1_000,
        )
        .map_err(super::debug)?;
        player.advance_batch_revision().map_err(super::debug)?;
        Some(selection)
    } else {
        None
    };
    assert_eq!(
        player
            .owned_conditions()
            .appearance_at(owner.owner_now().get())
            .cloned(),
        outfit,
    );
    let map = owner.bundle_map().ok_or("sewer map")?;
    let effect_cursor = map
        .facts
        .movement_effects_since(0)
        .last()
        .map_or(0, |cue| cue.0);
    Ok(BeforeShock {
        effect_cursor,
        health: player.vitals().health,
        outfit,
    })
}

pub(super) struct ShockExchange<'a> {
    pub(super) command_id: u64,
    pub(super) payload: &'a [u8],
    pub(super) disposition: UseDisposition,
}

pub(super) async fn assert_exactly_once(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    actor: ExactActorRef,
    exchange_result: ShockExchange<'_>,
    before: BeforeShock,
    target: crate::map::overlay::TilePos,
) -> TestResult {
    let ShockExchange { command_id, payload, disposition: original } = exchange_result;
    let now = owner.owner_now().get();
    let observe = async || {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let player = states
            .get(&runtime, actor, admitted.game_session_id)
            .ok_or("after shock")?;
        let conditions = player.owned_conditions();
        assert_eq!(
            conditions.displayed_temporary_appearance_at(now + 3_999_999),
            conditions.displayed_temporary_appearance_at(now),
        );
        assert_eq!(
            conditions.displayed_temporary_appearance_at(now + 4_000_000),
            before
                .outfit
                .as_ref()
                .map(TemporaryDisplayedAppearance::Outfit),
        );
        Ok::<_, &'static str>((
            player.vitals().health,
            match conditions.displayed_temporary_appearance_at(now) {
                Some(TemporaryDisplayedAppearance::Outfit(selection)) => Some(selection.clone()),
                _ => None,
            },
            conditions.appearance_at(now + 4_000_000).cloned(),
            conditions
                .displayed_temporary_appearance_at(now + 60_000_000)
                .is_none(),
        ))
    };
    let after = observe().await?;
    assert_eq!(after.0, before.health - 35);
    assert!(matches!(
        &after.1, Some(selection)
            if selection.outfit_key == "oteryn:outfit.source.canary.look33"
    ));
    assert_eq!(after.2, before.outfit);
    assert!(after.3);
    assert_eq!(original, UseDisposition::NothingToUse);

    let map = owner.bundle_map().ok_or("sewer map")?;
    let effects = map.facts.movement_effects_since(before.effect_cursor);
    assert_eq!(
        effects
            .iter()
            .map(|&(_, at, effect)| (at, effect))
            .collect::<Vec<_>>(),
        [(target, 2), (target, 12)],
    );
    let (_, replay, _) = exchange(owner, admitted, command_id, payload, None).await?;
    assert_eq!(replay, original);
    assert_eq!(observe().await?, after);
    assert_eq!(map.facts.movement_effects_since(before.effect_cursor), effects);
    Ok(())
}
