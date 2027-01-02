//! Supplies bought outside the puzzle. MOVE, USE and STEP remain the production owners.
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    fixture::{Harness, debug, id},
    quest_world_callbacks_fixtures::input_item,
};
use crate::gameplay_transport::{
    connection::{FreshAdmissionAuthority, UseCommand},
    item_view::ItemKey,
};
use crate::map::view::MapFacts;
use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};
use oteryn_protocol_oteryn::world_object::{
    UseDisposition, UseIntent, UseTarget, WorldObjectTarget,
};

type Owner<'a, 'b, 'c> = ComposedFreshAdmission<'a, 'b, 'c>;

async fn carried(h: &Harness, item: u16) -> TestResult<[u8; 16]> {
    let uuid:sqlx::types::Uuid=sqlx::query_scalar(
        "SELECT i.item_instance_id FROM game_item_instances i JOIN game_item_container_entries e USING(item_instance_id)
         WHERE e.character_id=encode($1,'hex')::uuid AND i.lifecycle=1 AND i.definition_production_key=$2")
        .bind(id(41).as_slice()).bind(format!("oteryn:item.tibia.i{item}")).fetch_one(&h.pool).await?;
    Ok(*uuid.as_bytes())
}

pub(super) async fn supplies(
    h: &Harness,
    owner: &Owner<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult {
    let session = admitted.game_session_id;
    let fence = admitted.item_fence.ok_or("item fence")?;
    // The fire rune requires the durable world policy as well as the local combat room.
    super::full_world_support::publish_pvp_field_policy(h, fence.runtime_scope).await?;
    for (n, item) in [(7201, 3052), (7202, 6299), (7203, 2874), (7204, 3188)] {
        input_item(
            owner,
            fence,
            &Offering {
                position: Position {
                    x: 32874,
                    y: 32275,
                    floor: -14,
                },
                item: format!("oteryn:item.tibia.i{item}"),
                count: 1,
            },
            n,
            true,
        )
        .await?;
    }
    let vial = carried(h, 2874).await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_item_fluid_states(item_instance_id,world_id,fluid_subtype,last_transaction_id)
         SELECT item_instance_id,world_id,1,game_character_uuid_v7() FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(vial.as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    use crate::durability::character_build::{
        BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
    };
    let formula = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.training_formula())
        .ok_or("training formula")?;
    let druid = convert_vocation(formula, &DurableBuildState::default(), "druid").map_err(debug)?;
    let trained =
        DurableBuildState::new(druid.vocation(), (10, 0), druid.skills()).map_err(debug)?;
    for (serial, cause, before, after) in [
        (
            205,
            BuildCause::VocationChoice,
            DurableBuildState::default(),
            druid.clone(),
        ),
        (206, BuildCause::Training, druid, trained.clone()),
    ] {
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(debug)?
            .ok_or("caster fence")?;
        owner
            .root
            .commit_character_build(
                owner.character,
                owner.holder,
                fence,
                BuildChangeRequest {
                    occurrence: BuildOccurrence::from_bytes(id(serial)).map_err(debug)?,
                    cause,
                    before,
                    after,
                    pruned_stance: None,
                },
                formula,
            )
            .await
            .map_err(debug)?;
    }
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let runtime = owner.runtime.lock().await;
    let mut states = owner.states.spell_states.lock().await;
    let facts = crate::spell::cast::CharacterCastFacts {
        level: 50,
        magic_level: u32::from(trained.magic().0),
        ..crate::gameplay_transport::actor_spell::tests::FACTS
    };
    let mut caster = crate::spell::cast::PlayerSpellState::new(facts, 0, 0).ok_or("caster")?;
    caster.make_playable(owner.owner_now()).map_err(debug)?;
    *states.get_mut(&runtime, actor, session).ok_or("caster")? = caster;
    assert!(states.load_owned_build(&runtime, actor, session, &trained));
    states
        .get_mut(&runtime, actor, session)
        .ok_or("caster")?
        .enable_owned_training(&trained, formula)
        .map_err(debug)?;
    Ok(())
}

fn command(admitted: &AdmittedSession, command_id: u64) -> UseCommand {
    UseCommand {
        game_session_id: admitted.game_session_id,
        command_id,
        item_fence: admitted.item_fence,
    }
}

pub(super) async fn pour(
    h: &Harness,
    owner: &Owner<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult {
    let map = owner.bundle_map().ok_or("map")?;
    let key =
        oteryn_world_bundle::bundle::placement_key(-14, 32878, 32270, 0).ok_or("water cell")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let outcome = owner
        .use_fluid_map(
            admitted.runtime_actor.ok_or("actor")?,
            command(admitted, 80001),
            ItemKey::Instance(carried(h, 2874).await?),
            WorldObjectTarget {
                placement,
                expected_revision: map.facts.object_revision(key),
            },
        )
        .await
        .ok_or("pour water")?;
    assert_eq!(outcome.disposition, UseDisposition::Committed);
    Ok(())
}

pub(super) async fn fire(
    h: &Harness,
    owner: &Owner<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult {
    let rune = ItemKey::Instance(carried(h, 3188).await?);
    let intent = UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::new(1).ok_or("rune")?),
        use_with: None,
        use_with_map_item: None,
        use_with_position: Some(oteryn_protocol_oteryn::actor_spell::SpellTargetPosition {
            x: 32884,
            y: 32270,
            floor: -14,
        }),
    };
    // A loaded machine can miss the pass deadline; the same command then resumes its cast.
    let mut outcome = None;
    for _ in 0..3 {
        outcome = owner
            .use_rune(
                admitted.runtime_actor.ok_or("actor")?,
                command(admitted, 80002),
                intent.clone(),
                Some(rune),
                true,
                true,
            )
            .await;
        if outcome.is_some() {
            break;
        }
    }
    let outcome = outcome.ok_or("fire field")?;
    assert_eq!(outcome.disposition, UseDisposition::Committed);
    Ok(())
}

pub(super) fn forms(owner: &Owner<'_, '_, '_>, open: bool, portal: bool) -> TestResult {
    use crate::map::overlay::TilePos;
    let map = owner.bundle_map().ok_or("map")?;
    for (x, y, appearance) in [
        (32873, 32263, 2772 + u16::from(open)),
        (32874, 32263, 2094 + 4 * u16::from(open)),
        (32875, 32263, 2095 + 4 * u16::from(open)),
        (32874, 32264, 2096 + 4 * u16::from(open)),
        (32875, 32264, 2097 + 4 * u16::from(open)),
        (32881, 32270, if portal { 1949 } else { 1842 }),
    ] {
        let at = TilePos { x, y, floor: -14 };
        let tile = map.overlay.base().tile(x, y, -14).ok_or("room tile")?;
        assert_eq!(
            map.facts
                .base_entry(at, 1, tile.ids()[1])
                .ok_or("room form")?
                .appearance_id,
            appearance,
            "form at {at:?}"
        );
    }
    if portal {
        let at = TilePos {
            x: 32881,
            y: 32270,
            floor: -14,
        };
        let gates = crate::gameplay_transport::quest_callbacks::CallbackPortals {
            inner: &map.facts,
            map: Some(map),
            callbacks: owner.callback_content(),
            blocked_callback: None,
        };
        assert!(
            !map.facts
                .quest_callback_blocked(map.overlay.base(), at, false),
            "stone must release"
        );
        assert!(
            gates.unique_step(at).is_some(),
            "portal needs a single STEP binding"
        );
        let pos = crate::foundation::MovementLocalPosition {
            x: 32881,
            y: 32270,
            floor: 14,
        };
        assert!(gates.blocked_step(pos).is_some(), "portal landing binding");
    }
    Ok(())
}

pub(super) async fn check(h: &Harness, expected: i64) -> TestResult {
    let consumed:i64=sqlx::query_scalar(
        "SELECT count(*) FROM game_quest_callback_consumptions c JOIN game_item_instances i USING(item_instance_id)
         WHERE transition_key='oteryn:quest-callback/dreamers-challenge/dream-room' AND i.lifecycle=2 AND i.quantity=0"
    ).fetch_one(&h.pool).await?;
    assert_eq!(consumed, expected, "rings and live field");
    let payments: i64 = sqlx::query_scalar(
        "SELECT count(DISTINCT transaction_id) FROM game_quest_callback_consumptions
         WHERE transition_key='oteryn:quest-callback/dreamers-challenge/dream-room'",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        payments,
        i64::from(expected > 0),
        "single altar transaction"
    );
    let tile =
        oteryn_world_bundle::bundle::placement_key(-14, 32878, 32270, 0).ok_or("water tile")?;
    let pools: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_item_fluid_splashes
         WHERE substring(placement FROM 33 FOR 7)=$1 AND fluid_subtype=1",
    )
    .bind(&tile.to_be_bytes()[..7])
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        pools,
        i64::from(expected == 0),
        "water survives only a refusal"
    );
    Ok(())
}

macro_rules! dream_room {
    ($player:ident,$h:expr) => {{
        Box::pin(async {
            use super::dreamer_room_fixtures as room;
            let h = $h;
            $player.arrived(pos(32874, 32275, 14)).await?;
            room::forms(&$player.owner, false, false)?;
            room::supplies(h, &$player.owner, &$player.admitted).await?;
            $player.drop_item(pos(32881, 32267, 14), 3052, 1).await?;
            $player.walk(pos(32881, 32273, 14), 1).await?;
            $player.drop_item(pos(32881, 32273, 14), 6299, 1).await?;
            $player.use_item(pos(32873, 32263, 14), 2772, None).await?;
            room::forms(&$player.owner, true, false)?;
            $player.walk(pos(32878, 32270, 14), 1).await?;
            room::pour(h, &$player.owner, &$player.admitted).await?;
            room::forms(&$player.owner, true, false)?;
            $player.walk(pos(32881, 32271, 14), 0).await?;
            $player.tick(Duration::from_millis(450))?;
            let (denied, _) = $player
                .owner
                .paced_step(
                    $player.admitted.runtime_actor.ok_or("actor")?,
                    $player.admitted.game_session_id,
                    StepDirection::North,
                )
                .await;
            assert_ne!(
                denied.disposition,
                StepDisposition::Moved,
                "no entry without fire"
            );
            room::check(h, 0).await?;
            $player.walk(pos(32884, 32270, 14), 1).await?;
            $player.tick(Duration::from_millis(450))?;
            room::fire(h, &$player.owner, &$player.admitted).await?;
            room::forms(&$player.owner, true, true)?;
            $player.walk(pos(32881, 32271, 14), 0).await?;
            $player.tick(Duration::from_millis(450))?;
            // The portal is in a protection zone. Refusal must not debit any
            // of the four offerings or close the portal during the lock.
            let (locked, _) = $player
                .owner
                .paced_step(
                    $player.admitted.runtime_actor.ok_or("actor")?,
                    $player.admitted.game_session_id,
                    StepDirection::North,
                )
                .await;
            assert_eq!(locked.disposition, StepDisposition::Blocked);
            room::check(h, 0).await?;
            room::forms(&$player.owner, true, true)?;
            room::wait_for_entry(h, &$player.owner).await?;
            $player.tick(Duration::from_millis(450))?;
            room::verify_entry(&$player.owner, &$player.admitted).await?;
            let (entered, _) = $player
                .owner
                .paced_step(
                    $player.admitted.runtime_actor.ok_or("actor")?,
                    $player.admitted.game_session_id,
                    StepDirection::North,
                )
                .await;
            assert_eq!(entered.disposition, StepDisposition::Moved);
            $player.arrived(pos(32920, 32296, 13)).await?;
            room::forms(&$player.owner, false, false)?;
            room::check(h, 3).await?;
            super::TestResult::Ok(())
        })
        .await?;
    }};
}
pub(super) use dream_room;

pub(super) fn field_policy(
    owner: &mut Owner<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult {
    use crate::gameplay_transport::{
        capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
        world_required_capabilities::BoundRequiredCapabilities,
    };
    owner.required_capabilities = BoundRequiredCapabilities::for_channel_boot(
        &[11, 30],
        crate::foundation::RuntimeScopeRefV1::channel(owner.world_id, admitted.channel_id),
        1,
        "policy-1",
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
    )
    .map_err(debug)?;
    Ok(())
}

pub(super) async fn verify_entry(
    owner: &Owner<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult {
    use crate::map::floor;
    let map = owner.bundle_map().ok_or("bundle")?;
    let rt = owner.runtime.lock().await;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let sess = admitted.game_session_id;
    let origin = rt.read_actor_position(actor).map_err(debug)?;
    let dir = crate::movement::CardinalStep::North;
    let mut gates = crate::gameplay_transport::quest_callbacks::CallbackPortals {
        inner: &map.facts,
        map: Some(map),
        callbacks: owner.callback_content(),
        blocked_callback: None,
    };
    let cells = &owner.movement_cells;
    if let Some(at) = floor::blocked_step_source(&rt, cells, origin.position(), dir, &map.facts) {
        let (gate, key) = gates.blocked_step(at).ok_or("blocked source")?;
        let landing = crate::gameplay_transport::quest_callbacks::blocked_step_destination(gate)
            .ok_or("landing")?;
        let _proof = floor::prepare_scripted_quest_teleport_facing(
            &rt,
            cells,
            actor,
            sess,
            origin,
            landing,
            false,
            &map.facts,
            None,
            gate.effects.scripted_teleport,
        )
        .map_err(|e| format!("landing {landing:?} {e:?}"))?;
        gates.blocked_callback = Some((at, gate, key));
    }
    let _proof = floor::prepare_bundle_step(&rt, cells, actor, sess, origin, dir, false, &gates)
        .map_err(|e| format!("portal step {e:?}"))?;
    Ok(())
}

pub(super) async fn wait_for_entry(h: &Harness, owner: &Owner<'_, '_, '_>) -> TestResult {
    let remaining:i64=sqlx::query_scalar(
        "SELECT greatest(0,ceil(1000*extract(epoch FROM pz_block_until-clock_timestamp())))::bigint FROM game_character_pvp_state WHERE character_id=encode($1,'hex')::uuid"
    ).bind(id(41).as_slice()).fetch_optional(&h.pool).await?.unwrap_or_default();
    tokio::time::sleep(std::time::Duration::from_millis(remaining.try_into()?)).await;
    owner
        .root
        .expire_item_fluid_splashes(
            owner.character,
            *owner.world_id.as_bytes(),
            *owner.channel_id.as_bytes(),
        )
        .await
        .map_err(debug)?;
    Ok(())
}
