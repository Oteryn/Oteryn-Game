//! One Premium character on the shipped map. Only travel between sites, the
//! purchased tongue and the four gems are prepared. No quest state is seeded.
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult,
    fixture::{Harness, debug, id},
    quest_world_callbacks_fixtures::{input_item, local, offering, wire},
    scenario_thread,
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::{fresh_admission::FreshAdmissionStore, item_mint::TypedDefinitionRef};
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{FirstEntryOutcome, FreshAdmissionAuthority},
    item_ref_admission::NativeItemWeights,
    last_position::AdmissionPosition,
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
};
use crate::map::{
    overlay::TilePos,
    view::{MapFacts, placement_key},
};
use oteryn_gameplay_quests::quest::{
    lions_rock::QUESTLINE,
    loader::load_embedded_quest_state,
    world_callbacks::{self, Callback, Offering, Position},
};
use oteryn_protocol_oteryn::{
    world_object::{UseDisposition, WorldObjectTarget, decode_use_result, encode_use_intent},
    world_spatial::{StepDirection, StepDisposition, decode_step_result, encode_step_intent},
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

#[test]
fn lions_rock_entry_to_fountain() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    let start = Instant::now();
    scenario_thread::run_async_with_stack(256 << 20, async move |_| {
        let h =
            Harness::create_with_admission_seed(admin, "lions_rock_journey", false, false).await?;
        scenario_thread::with_fixture(h, journey).await
    })?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED lions_rock_entry_to_fountain duration={:?}",
        start.elapsed()
    );
    Ok(())
}

fn tile(p: Position) -> TilePos {
    TilePos {
        x: p.x,
        y: p.y,
        floor: p.floor,
    }
}

fn at(c: &Callback) -> TestResult<Position> {
    c.selector
        .native
        .as_ref()
        .map(|s| s.position)
        .or(c.selector.position)
        .ok_or_else(|| c.key.clone().into())
}

async fn journey(h: &Harness) -> TestResult {
    let source = load_embedded_quest_state("content-1").map_err(debug)?;
    let callbacks = world_callbacks::load_for(source.catalogue())?;
    let find = |name: &str| {
        callbacks
            .iter()
            .find(|c| c.key.ends_with(name))
            .ok_or_else(|| format!("missing {name}"))
    };
    let entry = find("m01b/lions-rock/s1/entry")?;
    let flower = find("m07/lion-flower-west")?;
    let well = find("m07/lion-well")?;
    let strength = find("m07/lion-strength")?;
    let tears = find("m07/lion-tears")?;
    let beauty = find("m07/lion-beauty")?;
    let flame = find("lions-rock-inner-sanctum-entry")?;
    let amphora = find("m44-lions-amphora-1")?;
    let signs = [
        find("authored-lions-rock-inscription-hyena")?,
        find("authored-lions-rock-inscription-lizard")?,
        find("authored-lions-rock-inscription-snake")?,
        find("authored-lions-rock-inscription-scorpion")?,
    ];
    let ritual = find("lions-rock/ritual")?;
    let fountain = find("lions-rock/fountain")?;
    let start = Position {
        x: at(entry)?.x + 1,
        ..at(entry)?
    };
    let request = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let world = super::source_world_crop::node_regions(
        TilePos {
            x: at(ritual)?.x - 9,
            y: at(signs[2])?.y - 3,
            floor: at(ritual)?.floor,
        },
        TilePos {
            x: at(tears)?.x + 4,
            y: at(beauty)?.y + 3,
            floor: at(flower)?.floor,
        },
        tile(start),
        native,
    )?;
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let server_digest = generation.identity().server_artifact_digest();
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        server_digest,
        generation.identity().client_artifact_digest(),
        activation.frame_binding().digest(),
        world.map_revision_digest(),
        (
            i32::from(start.x),
            i32::from(start.y),
            -i16::from(start.floor),
        ),
    );
    let deps = Dependencies::with_content(
        pin,
        activation.qualified_room().clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let mut admitted = deps.admitted;
    let sessions = FreshAdmissionStore::from_root(h.root.clone());
    let current = sessions.current_session(admitted.game_session_id).await?;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                deps.actor,
                admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
    }
    super::tutorial_vitals_fixture::publish_native_activation(h, &activation).await?;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("entry fence")?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence,
            server_digest,
            request.operation(),
        )
        .await
        .map_err(debug)?;
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence,
            &NativeItemWeights(native),
            &crate::durability::starter_grant::StarterTemplate {
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..crate::durability::starter_grant::StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;

    let (consumer, clock, premium_activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &premium_activation.activation_id,
            premium_activation.switch_over_us,
            premium_activation.switch_over_us + 60_000_000,
        )
        .await?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(premium_activation),
        Some(h.root.clone()),
    );
    let mut owner = deps.owner(h, &authority);
    owner.premium_coordinator = Some(&premium);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(source.catalogue().clone()));
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence);
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 13, 15, 16, 18])
            .ok_or("journey capabilities")?;
    let quest_fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "entry quest fence")?
        .ok_or("entry session")?;
    assert!(owner.track_restored(
        admitted.game_session_id,
        deps.actor,
        &AdmissionPosition::FirstLogin,
        quest_fence
    ));
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_premium(id(40), admitted.game_session_id);
    owner.admit_quest_session(&admitted).await;
    deps.initialize(&owner).await;

    let mut player = Player {
        owner: &mut owner,
        session: &mut admitted,
        command: 0,
    };
    player.step(start, StepDirection::West, at(entry)?).await?;
    for flag in &entry.storage {
        assert_eq!(track(h, &flag.track).await?, 1);
    }
    assert_eq!(track(h, QUESTLINE).await?, 0);

    for (producer, dx, dy) in [(flower, 0, 1), (well, -1, 0)] {
        player.approach(producer, dx, dy).await?;
        player
            .use_object(producer, UseDisposition::Committed)
            .await?;
        let gift = producer.item_reward().as_ref().ok_or("pickup")?;
        assert_eq!(carried(h, &gift.item).await?, i64::from(gift.count));
        assert_eq!(track(h, QUESTLINE).await?, 1);
    }

    let origin = Position {
        x: at(flame)?.x + 1,
        ..at(flame)?
    };
    player.step(origin, StepDirection::West, origin).await?;
    assert_eq!(track(h, QUESTLINE).await?, 1);
    let tongue = strength.item_on_target.as_ref().ok_or("tongue")?;
    input_item(
        player.owner,
        fence,
        &Offering {
            position: at(strength)?,
            item: tongue.item.clone(),
            count: tongue.count,
        },
        71,
        true,
    )
    .await?;
    for (trial, dx, dy, stage) in [(strength, -1, 0, 2), (tears, 1, -1, 3), (beauty, 0, 1, 4)] {
        let input = trial.item_on_target.as_ref().ok_or("trial input")?;
        assert_eq!(carried(h, &input.item).await?, i64::from(input.count));
        player.approach(trial, dx, dy).await?;
        player.use_object(trial, UseDisposition::Committed).await?;
        assert_eq!(carried(h, &input.item).await?, 0);
        assert_eq!(track(h, &trial.storage[0].track).await?, 1);
        assert_eq!(track(h, QUESTLINE).await?, stage);
    }
    player
        .step(
            origin,
            StepDirection::West,
            flame.teleport.ok_or("inner sanctum")?,
        )
        .await?;
    assert_eq!(track(h, QUESTLINE).await?, 4);
    let ring = at(amphora)?;
    player
        .step(
            Position {
                y: ring.y - 1,
                ..ring
            },
            StepDirection::South,
            ring,
        )
        .await?;
    let scroll = amphora.item_reward().as_ref().ok_or("scroll")?;
    assert_eq!(track(h, QUESTLINE).await?, 5);
    for (n, sign) in signs.iter().enumerate() {
        let pos = at(sign)?;
        // A statue stands west of the scorpion inscription, so enter that one from the east.
        let (x, direction) = if sign.key.ends_with("scorpion") {
            (pos.x + 1, StepDirection::West)
        } else {
            (pos.x - 1, StepDirection::East)
        };
        player.step(Position { x, ..pos }, direction, pos).await?;
        assert_eq!(track(h, &sign.storage[0].track).await?, 1);
        assert_eq!(track(h, QUESTLINE).await?, 6 + i64::try_from(n)?);
        assert_eq!(carried(h, &scroll.item).await?, i64::from(scroll.count));
    }
    player.approach(ritual, 0, -1).await?;
    player.use_object(ritual, UseDisposition::Rejected).await?;
    assert_eq!(track(h, QUESTLINE).await?, 9);
    // The shipped ritual takes floor offerings via a central USE. The helper
    // mints each purchased gem, transfers it to the bag and commits its drop.
    for (n, gem) in ritual.offerings.iter().enumerate() {
        offering(player.owner, fence, gem, u64::try_from(n)? + 1).await?;
    }
    player.use_object(ritual, UseDisposition::Committed).await?;
    assert_eq!(track(h, QUESTLINE).await?, 10);
    let consumed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_quest_callback_consumptions WHERE transition_key=$1",
    )
    .bind(&ritual.key)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(consumed, i64::try_from(ritual.offerings.len())?);
    player
        .use_object(fountain, UseDisposition::Committed)
        .await?;
    let clock = &fountain.state_operations[0].track;
    let time = track(h, clock).await?;
    assert!(time > 0);
    let ordinary = fountain.item_reward().as_ref().ok_or("fountain prize")?;
    let pool = fountain
        .effects
        .mount_filtered_rewards
        .as_ref()
        .ok_or("draw")?;
    for replay in [false, true] {
        if replay {
            player
                .use_object(fountain, UseDisposition::Rejected)
                .await?;
        }
        assert_eq!(track(h, QUESTLINE).await?, 11);
        assert_eq!(track(h, clock).await?, time);
        let prizes: Vec<String> = sqlx::query_scalar(
            "SELECT plan #>> '{give,item}' FROM game_quest_reward_sources WHERE transition_key=$1",
        )
        .bind(&fountain.key)
        .fetch_all(&h.pool)
        .await?;
        let [prize] = prizes.as_slice() else {
            return Err(format!("expected one draw: {prizes:?}").into());
        };
        assert!(
            pool.eligible_items(ordinary, false)
                .any(|item| item == prize)
        );
        for item in pool.eligible_items(ordinary, false) {
            assert_eq!(
                carried(h, item).await?,
                if item == prize {
                    i64::from(ordinary.count)
                } else {
                    0
                }
            );
        }
        let earned: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1",
        )
        .bind(&fountain.achievements[0])
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(earned, 1);
    }
    Ok(())
}

async fn track(h: &Harness, key: &str) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(key)
            .fetch_optional(&h.pool)
            .await?
            .unwrap_or_default(),
    )
}

async fn carried(h: &Harness, item: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT coalesce(sum(i.quantity),0)::bigint FROM game_item_instances i JOIN game_item_container_entries e USING(item_instance_id) WHERE i.definition_production_key=$1 AND i.lifecycle=1").bind(item).fetch_one(&h.pool).await?)
}

struct Player<'a, 'b, 'c, 'd> {
    owner: &'a mut ComposedFreshAdmission<'b, 'c, 'd>,
    session: &'a mut AdmittedSession,
    command: u64,
}

impl Player<'_, '_, '_, '_> {
    async fn travel(&self, p: Position) -> TestResult {
        super::l6_native_signs_fixtures::relocate(
            self.owner,
            self.session.runtime_actor.ok_or("actor")?,
            self.session.game_session_id,
            p,
        )
        .await
        .map_err(|e| format!("travel to {p:?}: {e}").into())
    }
    async fn approach(&self, c: &Callback, dx: i16, dy: i16) -> TestResult {
        let p = at(c)?;
        self.travel(Position {
            x: p.x.checked_add_signed(dx).ok_or("x")?,
            y: p.y.checked_add_signed(dy).ok_or("y")?,
            ..p
        })
        .await
    }
    async fn send(&mut self, kind: u32, payload: Vec<u8>) -> TestResult<Vec<u8>> {
        self.command += 1;
        self.owner.clock_origin = self
            .owner
            .clock_origin
            .checked_sub(Duration::from_secs(2))
            .ok_or("clock")?;
        Box::pin(wire(self.owner, self.session, self.command, kind, payload)).await
    }
    async fn step(&mut self, from: Position, direction: StepDirection, to: Position) -> TestResult {
        self.travel(from).await?;
        let response = self.send(1, encode_step_intent(direction)).await?;
        assert_eq!(
            decode_step_result(&response).map_err(debug)?,
            StepDisposition::Moved,
            "from {from:?}"
        );
        assert_eq!(
            self.owner
                .runtime
                .lock()
                .await
                .read_actor_position(self.session.runtime_actor.ok_or("actor")?)
                .map_err(debug)?
                .position(),
            local(to),
            "from {from:?}"
        );
        Ok(())
    }
    async fn use_object(&mut self, c: &Callback, expected: UseDisposition) -> TestResult {
        let map = self.owner.bundle_map().ok_or("map")?;
        let native = c.selector.native.as_ref().ok_or("native")?;
        let key = placement_key(tile(native.position), native.ordinal).ok_or("placement")?;
        let mut placement = map.overlay.base().digest().to_vec();
        placement.extend_from_slice(&key.to_be_bytes());
        let payload = encode_use_intent(&WorldObjectTarget {
            placement,
            expected_revision: map.facts.object_revision(key),
        })
        .map_err(debug)?;
        let response = self.send(2, payload).await?;
        assert_eq!(
            decode_use_result(&response).map_err(debug)?,
            expected,
            "{}",
            c.key
        );
        Ok(())
    }
}
