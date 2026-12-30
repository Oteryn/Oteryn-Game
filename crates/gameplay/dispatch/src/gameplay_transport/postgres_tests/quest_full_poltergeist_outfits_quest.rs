//! One Premium character, campaign entry through the Poltergeist rewards.
//! Prepare the published level, distant travel and market-bought materials only.
use super::fixture::{Harness, debug, id};
use super::questpc7_outfit_items_fixtures::quantity;
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
    quest_world_callbacks_fixtures as world, questpc7_feaster_fixtures as campaign,
    questpc7_ferumbras_fixtures as actions, reset,
};
use crate::foundation::{ChannelRuntimeV1, ExactActorRef};
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::item_view::ItemKey;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks::{self, Position};
use oteryn_protocol_oteryn::world_object::{UseIntent, UseTarget};
use oteryn_protocol_oteryn::{world_object::UseDisposition, world_spatial::StepDirection};
use std::{sync::Arc, time::Instant};

#[test]
fn poltergeist_from_norbert_to_mainstreet_nightmare() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_async_with_stack(
        256 << 20,
        async |admin| {
            reset();
            let h = Harness::create_quest_reward(admin, "poltergeist_journey", false).await?;
            prepare_current_session(&h).await?;
            let rows = world_callbacks::load()?;
            let find = |name: &str| {
                rows.iter()
                    .find(|c| c.key == format!("oteryn:quest-callback/{name}"))
                    .ok_or_else(|| format!("missing {name}"))
            };
            let entry = find("questpc7-feaster-entry")?;
            let trigger = entry.selector.position.ok_or("campaign entry")?;
            let start = Position {
                x: trigger.x - 1,
                ..trigger
            };
            let pale = find("q115-feaster-pale-worm")?;
            let initial_level = pale
                .effects
                .encounter
                .as_ref()
                .ok_or("Pale Worm")?
                .minimum_level;
            let world_id = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
            let (controller, activated) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    world_id,
                    "content-1",
                )?;
            let generation = controller.active().ok_or("active generation")?;
            let native = generation.native_gameplay().ok_or("native profiles")?;
            let mut objects = campaign::objects()?;
            let mut cells = vec![];
            for row in rows
                .iter()
                .filter(|c| c.key.starts_with("oteryn:quest-callback/q115-feaster-"))
            {
                let p = row.selector.position.ok_or("trigger")?;
                objects.push((p, row.selector.appearance.ok_or("appearance")?));
                cells.push(p);
                cells.extend(row.teleport);
                if let Some(e) = &row.effects.encounter {
                    cells.extend(e.players.iter().flat_map(|p| [p.from, p.to]));
                    cells.extend(e.monsters.iter().map(|m| m.position));
                }
            }
            let world = world::world_cells(
                entry,
                trigger,
                entry.selector.appearance.ok_or("entry")?,
                1,
                &objects,
                &[],
                Some((native, &campaign::native_items()?)),
                &cells,
            )?;
            let cells = world
                .movement_cells(activated.qualified_room().movement_cells())
                .map_err(debug)?;
            let frame = world.frame_binding_digest(world_id);
            let room = activated
                .qualified_room()
                .bundle_view(
                    cells.clone(),
                    frame,
                    world.map_revision_digest(),
                    crate::content::NativeEntryStart {
                        x: i32::from(start.x),
                        y: i32::from(start.y),
                        floor: -i16::from(start.floor),
                    },
                )
                .ok_or("bundle room")?;
            let pin = crate::content::channel_content_pin::ChannelContentPin::from_activation(
                world_id,
                1,
                generation.identity().server_artifact_digest(),
                generation.identity().client_artifact_digest(),
                frame,
                world.map_revision_digest(),
                (
                    i32::from(start.x),
                    i32::from(start.y),
                    -i16::from(start.floor),
                ),
            );
            let deps = Dependencies::with_content_and_capacity(
                pin,
                room.clone(),
                native.spell_book().clone(),
                64,
            )?;
            native
                .install_companion_policies(&mut *deps.runtime.lock().await)
                .map_err(debug)?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;

            let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
            h.root
                .latch_premium_activation(
                    &activation.activation_id,
                    activation.switch_over_us,
                    activation.switch_over_us + 60_000_000,
                )
                .await
                .map_err(debug)?;
            let premium = SpellPremiumCoordinator::new(
                consumer,
                Some(clock),
                Some(activation),
                Some(h.root.clone()),
            );
            let mut owner = deps.owner(&h, &authority);
            owner.premium_coordinator = Some(&premium);
            owner.admit_premium(id(40), deps.admitted.game_session_id);
            owner.active_generation = Some(generation);
            owner.movement_cells = (&cells).into();
            owner.rooms = crate::gameplay_transport::SeamRooms::new(Some(&room), Some(&room));
            owner.quest_catalogue = Some(Arc::new(
                oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                    .map_err(debug)?
                    .catalogue()
                    .clone(),
            ));
            let mut admitted = deps.admitted;
            admitted.runtime_actor = Some(deps.actor);
            sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
            sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice()).bind(frame.as_slice()).execute(&h.pool).await?;
            super::srx3_activity_source_fixture::prepare_player(
                &h,
                &owner,
                &mut admitted,
                initial_level,
            )
            .await?;
            h.root
                .grant_starter_items(
                    &authority,
                    &h.node,
                    &admitted.item_fence.ok_or("item fence")?,
                    &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
                    &crate::durability::starter_grant::StarterTemplate {
                        definition: crate::durability::item_mint::TypedDefinitionRef {
                            family: "Item".into(),
                            production_key: "oteryn:item.tibia.i2854".into(),
                            revision_ref: "definition-r1".into(),
                        },
                        ..crate::durability::starter_grant::StarterTemplate::main()
                    },
                )
                .await
                .map_err(debug)?;
            owner.admit_quest_session(&admitted).await;
            Box::pin(campaign::exercise(&mut owner, &mut admitted, &h)).await?;
            journey(&mut owner, &mut admitted, &h, &rows, start).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED poltergeist duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

const HOOD: u32 = 32630;
const CLAW: u32 = 32631;
const BASE: &str = "oteryn:outfit.poltergeist/quest-grant/0";
const CAPE: &str = "oteryn:item-grant.outfit.1270-1271.addon1";
const EYES: &str = "oteryn:item-grant.outfit.1270-1271.addon2";

async fn norbert(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    start: Position,
    name: &str,
) -> TestResult<String> {
    let actor = admitted.runtime_actor.ok_or("actor")?;
    super::l6_native_signs_fixtures::relocate(owner, actor, admitted.game_session_id, start)
        .await?;
    let report = oteryn_gameplay_quests::quest::reward_callbacks::load()?
        .into_iter()
        .find(|c| c.key == format!("oteryn:quest-reward/questpc7-feaster-{name}"))
        .ok_or("report")?;
    let npc = {
        let runtime = owner.runtime.lock().await;
        runtime
            .visible_entities()
            .npcs
            .into_iter()
            .find_map(|n| {
                (runtime.npc_key(n.actor) == Some(report.npc.as_str())).then_some(
                    oteryn_protocol_oteryn::world_spatial_entities::EntityRef {
                        identity: n.actor.placement_identity(),
                        generation: n.generation,
                    },
                )
            })
            .ok_or("Norbert")?
    };
    let command = admitted.continuity.next_command_id;
    super::grizzly_npc_fixtures::wire::talk(
        owner,
        admitted,
        npc,
        &[
            (command, "hi"),
            (
                command + 1,
                report.keywords.first().ok_or("report keyword")?.as_str(),
            ),
        ],
    )
    .await?;
    Ok(report.quest)
}

async fn journey(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    rows: &[world_callbacks::Callback],
    start: Position,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("actor")?;
    // Market purchases include a second hood for a fresh duplicate claim.
    for (i, item) in [HOOD, CLAW, HOOD].into_iter().enumerate() {
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|_| "fence")?
            .ok_or("fence")?;
        world::input_item(
            owner,
            fence.item_fence(),
            &world_callbacks::Offering {
                position: start,
                item: format!("oteryn:item.tibia.i{item}"),
                count: 1,
            },
            33000 + u64::try_from(i)?,
            true,
        )
        .await?;
    }
    assert_eq!(
        use_item(owner, admitted, h, HOOD, 800001).await?,
        UseDisposition::RequirementNotMet
    );
    rewards(h, &[], 2, 1, false).await?;
    for (i, name) in [
        "brain-head",
        "bell-3",
        "bell-4",
        "bell-5",
        "netherworld-32883",
        "unaz",
        "irgix",
        "vok",
        "zarganash-32962",
        "unwelcome",
        "dread-maiden",
        "fear-feaster",
        "pale-gate",
        "pale-worm",
    ]
    .into_iter()
    .enumerate()
    {
        let c = rows
            .iter()
            .find(|c| c.key == format!("oteryn:quest-callback/q115-feaster-{name}"))
            .ok_or("encounter callback")?;
        let p = c.selector.position.ok_or("trigger")?;
        let lever = c
            .effects
            .encounter
            .as_ref()
            .filter(|_| c.trigger == world_callbacks::Trigger::Use);
        let from = lever.map_or(Position { x: p.x - 1, ..p }, |e| e.players[0].from);
        super::l6_native_signs_fixtures::relocate(owner, actor, admitted.game_session_id, from)
            .await?;
        assert!(
            owner
                .refresh_source_party_presence(actor, admitted.game_session_id)
                .await
        );
        // The node reads the quest copy again after a kill or a step dropped it.
        owner
            .refresh_quest_session(admitted.game_session_id, false)
            .await;
        if c.trigger == world_callbacks::Trigger::Use {
            assert_eq!(
                actions::use_at(
                    owner,
                    admitted,
                    p,
                    c.selector.appearance.ok_or("use target")?
                )
                .await?,
                UseDisposition::Committed,
                "{name}"
            );
        } else {
            actions::step(owner, admitted, StepDirection::East).await?;
        }
        if name.starts_with("bell-") {
            assert_eq!(
                actions::value(
                    owner,
                    admitted,
                    "oteryn:quest-progress/questpc7/feaster/bells"
                )
                .await?,
                i64::try_from(i)? + 3
            );
            continue;
        }
        let actual = owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position();
        let Some(e) = &c.effects.encounter else {
            assert_eq!(actual, world::local(c.teleport.ok_or("gate")?));
            continue;
        };
        assert_eq!(actual, world::local(e.players[0].to), "{name}");
        let terminal = &e.monsters[0].creature;
        let boss = live_actor(&*owner.runtime.lock().await, terminal)?;
        let command = 900000 + u64::try_from(i)?;
        let (target, key) = if let Some(delay) = e.delayed_link_ms() {
            // Damage The Unwelcome for credit, then kill its delayed Brother Worm.
            use crate::foundation::{CommandId, CommandRef, OwnerDamageCommand};
            let mut runtime = owner.runtime.lock().await;
            let states = owner
                .states
                .spell_states
                .try_lock()
                .map_err(|_| "spell state busy")?;
            let due = owner.owner_now().get() + u64::from(delay) * 1000;
            crate::gameplay_transport::encounter_phases::tick(&mut runtime, &states, due);
            runtime
                .borrow_exact_actor_commit()
                .commit_damage_for_bound_attacker(
                    boss,
                    actor,
                    CommandRef::new(
                        admitted.game_session_id,
                        CommandId::new(899999).map_err(debug)?,
                    ),
                    0,
                    OwnerDamageCommand {
                        target: terminal.as_bytes(),
                        occurrence: b"feaster-boss-hit",
                        binding: b"feaster-boss-hit",
                        damage: 1,
                    },
                )
                .map_err(debug)?;
            let brother = &e.monsters[1].creature;
            (live_actor(&runtime, brother)?, brother)
        } else {
            (boss, terminal)
        };
        super::questpc7_native_deaths_fixtures::lethal_creature_with_quest_reactions(
            owner, admitted, target, command, key,
        )
        .await?;
        assert_eq!(
            actions::value(
                owner,
                admitted,
                &format!("oteryn:quest-progress/questpc7/feaster/{name}")
            )
            .await?,
            1,
            "{name}"
        );
        if name == "brain-head" {
            norbert(owner, admitted, start, "netherworld").await?;
            assert!(!owner.has_pending_quest_callback(admitted.game_session_id));
            assert_eq!(
                actions::value(
                    owner,
                    admitted,
                    "oteryn:quest-progress/questpc7/feaster/netherworld"
                )
                .await?,
                1
            );
        }
        eprintln!("Feaster credit {name}");
    }
    // The Pale Worm's death grants Beyonder with the outfit (Crystal creaturescripts_pale_worm_death.lua:19).
    rewards(h, &[BASE], 2, 1, true).await?;
    let quest = norbert(owner, admitted, start, "report").await?;
    assert_eq!(
        actions::value(
            owner,
            admitted,
            "oteryn:quest-progress/questpc7/feaster/programme"
        )
        .await?,
        7
    );
    let completed:bool=sqlx::query_scalar("SELECT completed_character_revision IS NOT NULL FROM game_character_quest_states WHERE quest_key=$1").bind(&quest).fetch_one(&h.pool).await?;
    assert!(completed);
    rewards(h, &[BASE], 2, 1, true).await?;
    assert_eq!(
        use_item(owner, admitted, h, HOOD, 800002).await?,
        UseDisposition::Committed
    );
    rewards(h, &[BASE, CAPE], 1, 1, true).await?;
    assert_eq!(
        use_item(owner, admitted, h, CLAW, 800003).await?,
        UseDisposition::Committed
    );
    rewards(h, &[BASE, CAPE, EYES], 1, 0, true).await?;
    // Already owned commits feedback only. The spare hood must survive.
    assert_eq!(
        use_item(owner, admitted, h, HOOD, 800004).await?,
        UseDisposition::Committed
    );
    rewards(h, &[BASE, CAPE, EYES], 1, 0, true).await
}

async fn rewards(
    h: &Harness,
    expected: &[&str],
    hood: i64,
    claw: i64,
    beyonder: bool,
) -> TestResult {
    assert_eq!(quantity(h, HOOD).await?, hood);
    assert_eq!(quantity(h, CLAW).await?, claw);
    let grants:Vec<String>=sqlx::query_scalar("SELECT unlock_key FROM game_account_appearance_unlock_receipts WHERE unlock_key=ANY($1) ORDER BY array_position($1,unlock_key)").bind(&[BASE,CAPE,EYES][..]).fetch_all(&h.pool).await?;
    assert_eq!(grants, expected);
    let achievements:(i64,i64)=sqlx::query_as("SELECT count(*) FILTER (WHERE achievement_key='oteryn:achievement/beyonder'),count(*) FILTER (WHERE achievement_key='oteryn:achievement/mainstreet_nightmare') FROM game_account_achievements").fetch_one(&h.pool).await?;
    assert_eq!(
        achievements,
        (i64::from(beyonder), i64::from(expected.contains(&EYES)))
    );
    Ok(())
}

async fn use_item(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    h: &Harness,
    item: u32,
    command_id: u64,
) -> TestResult<UseDisposition> {
    let source:sqlx::types::Uuid=sqlx::query_scalar("SELECT item_instance_id FROM game_item_instances WHERE definition_production_key=$1 AND lifecycle=1 ORDER BY item_instance_id LIMIT 1").bind(format!("oteryn:item.tibia.i{item}")).fetch_one(&h.pool).await?;
    let fence = owner
        .current_quest_fence(a.game_session_id)
        .await
        .map_err(|_| "fence")?
        .ok_or("fence")?;
    let reply = owner
        .use_event_item(
            a.runtime_actor.ok_or("actor")?,
            UseCommand {
                game_session_id: a.game_session_id,
                command_id,
                item_fence: Some(fence.item_fence()),
            },
            UseIntent {
                target: UseTarget::Item(std::num::NonZeroU64::MIN),
                use_with: None,
                use_with_map_item: None,
                use_with_position: None,
            },
            Some(ItemKey::Instance(*source.as_bytes())),
            false,
        )
        .await
        .map_err(|_| "voucher use")?
        .ok_or("voucher result")?;
    Ok(reply.disposition)
}

fn live_actor(runtime: &ChannelRuntimeV1, creature: &str) -> TestResult<ExactActorRef> {
    runtime
        .positioned_melee_census()
        .map_err(debug)?
        .into_iter()
        .map(|(actor, _, _)| actor)
        .find(|actor| runtime.matches_live_creature_identity(*actor, creature.as_bytes()))
        .ok_or_else(|| format!("missing live {creature}").into())
}
