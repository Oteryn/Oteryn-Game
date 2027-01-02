//! One fresh character earns Feyrist access, the treasure and the restored barrier and cloak.
//! Compact contact tiles and travel between regions, external coins, gems, rake, panpipes and teeth.
//! Level 30 comes from the Tooth Fairy fixture. No quest prerequisites are seeded.
//! All story items, kill credits and quest tracks are earned in the session.
use super::classic_quests_fixtures::{install_positions, progress, talk, talk_expecting};
use super::fixture::{Harness, debug, id, run};
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use oteryn_gameplay_quests::quest::{threatened_dreams as quest, world_callbacks::Position};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::world_object::UseDisposition;

use super::quest_world_callbacks_fixtures::{input_item, local, wire};
use oteryn_gameplay_quests::quest::world_callbacks::Offering;
use oteryn_protocol_oteryn::world_object::{MapUseTarget, UseIntent, UseTarget};

use super::threatened_dreams_treasure as fairy_treasure;

use super::l6_native_signs_fixtures::relocate;
use super::l6_paradox_native_fixtures::{at, step};
use super::threatened_dreams_treasure::{MOSAIC, object_target as target, quantity, use_site};

use oteryn_protocol_oteryn::world_object::{decode_use_result, encode_item_use_intent};
use std::time::Instant;
type EntityRef = oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
const NOTES: &str = "oteryn:item.tibia.i25242";
const FUR: &str = "oteryn:item.tibia.i25238";

const BOOK: &str = "oteryn:item.tibia.i25235";
const DOCTORED: &str = "oteryn:item.tibia.i25239";
const TALISMAN: &str = "oteryn:item.tibia.i25295";
const PLATINUM: &str = "oteryn:item.tibia.i3035";

#[test]
fn fresh_feyrist_treasure_and_nightmare_hunt() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    let start = Instant::now();
    let name = "threatened_dreams_hunt";
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        name,
        256 << 20,
        move || scenario(&admin),
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn scenario(configured_admin: &str) -> TestResult {
    let chest = super::quest_catalogue_chests_fixtures::cases()?
        .into_iter()
        .find(|chest| {
            chest
                .claim
                .ends_with("threatened_dreams.mission01.poacher_chest")
        })
        .ok_or("poacher chest")?;
    let loaded = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    let callbacks = oteryn_gameplay_quests::quest::world_callbacks::load_for(loaded.catalogue())?;
    let feathers = source_callbacks(&callbacks, "swan-feather-");
    let shrines = source_callbacks(&callbacks, "feyrist-");
    assert_eq!(feathers.len(), 5);
    assert_eq!(shrines.len(), 4);

    let find = |suffix: &str| {
        callbacks
            .iter()
            .find(|c| c.key.ends_with(suffix))
            .ok_or("missing journey callback")
    };
    let site = |suffix: &str| find(suffix)?.selector.position.ok_or("missing site");
    let table = site("/book-table-1")?;
    let camp = west(table);
    let trigger = camp;
    let tent = *find("/wolf-tent")?
        .selector
        .position_aliases
        .first()
        .ok_or("tent")?;
    let bones = site("/poacher-notes")?;
    let stone = site("/weeping-stone")?;
    let entry = find(quest::KROAZUR_ENTRY)?;
    let exit = find("threatened-dreams-kroazur-exit")?;
    let room_spec = entry.effects.encounter.as_ref().ok_or("Kroazur")?;
    let player = room_spec.players.first().ok_or("destination")?;
    let boss = room_spec.monsters.first().ok_or("boss")?;
    let home = west(player.from);
    let portal = exit.selector.native.as_ref().ok_or("exit")?;
    let mut props = vec![
        (bones, 2516, Default::default()),
        (portal.position, portal.appearance, Default::default()),
    ];
    for suffix in [
        "/book-table-1",
        "/poacher-notes",
        "/weeping-stone",
        quest::KROAZUR_ENTRY,
    ] {
        props.push((
            site(suffix)?,
            find(suffix)?.selector.appearance.ok_or("appearance")?,
            Default::default(),
        ));
    }
    let mut tiles = vec![
        camp,
        tent,
        south(tent),
        west(stone),
        home,
        player.to,
        boss.position,
        west(boss.position),
        west(portal.position),
        exit.teleport.ok_or("return")?,
    ];
    // Spread the hunt across clear tiles so corpses do not stack on the boss portal.
    let hunting_ground = |n: u16| Position {
        x: home.x - 40 + 2 * (n % 16),
        y: home.y + n / 16,
        ..home
    };
    let facts: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/mechanic-facts/threatened-dreams.json"
    ))?;
    let total = facts["nightmare_target"].as_u64().ok_or("kill objective")?;
    for n in 0..u16::try_from(total)? {
        let tile = hunting_ground(n);
        tiles.extend([west(tile), tile]);
    }
    for feather in &feathers {
        let site = feather.selector.position.ok_or("feather position")?;
        tiles.extend([site, south(site)]);
    }
    for shrine in &shrines {
        let site = shrine.selector.position.ok_or("shrine position")?;
        tiles.extend([west(site), shrine.teleport.ok_or("Feyrist destination")?]);
        if shrine.key.ends_with("-ice") {
            props.push((site, 7145, Default::default()));
        }
        props.push((
            site,
            shrine.selector.appearance.ok_or("shrine appearance")?,
            Default::default(),
        ));
    }
    {
        use fairy_treasure::{AGARIC, BEDS, MOSAIC, STONES};
        for (site, stack) in STONES.into_iter().chain(BEDS) {
            tiles.push(west(site));
            props.extend(
                stack
                    .iter()
                    .map(|&appearance| (site, appearance, Default::default())),
            );
        }
        for (site, appearance) in [(MOSAIC, 25380), (AGARIC, 25385)] {
            tiles.push(west(site));
            props.push((site, appearance, Default::default()));
        }
    }

    let pipes = site("/play-lake-panpipes")?;
    let herb = site("/qready1-threatened-raven-herb")?;
    tiles.extend([pipes, herb, west(herb)]);
    // Include transformation and night spawn appearances in the compact palette.
    props.extend([
        (south(camp), 25797, Default::default()),
        (south(camp), 25783, Default::default()),
    ]);
    let mut ponds = std::collections::BTreeMap::new();
    for callback in source_callbacks(&callbacks, "swan-pond-") {
        let cycle = callback
            .effects
            .item_reward_cycle
            .as_deref()
            .ok_or("pond cycle")?;
        ponds.entry(cycle).or_insert(callback);
    }
    assert_eq!(ponds.len(), 8);
    let mut objects = vec![find("/dark-moon-mirror")?];
    for number in 1..=5 {
        objects.push(find(&format!("/fairy-release-{number}"))?);
    }
    let mut anchors = Vec::new();
    for (kind, _, _, _, _) in LIGHTS {
        let row = find(&format!("/light-{kind}-gather"))?;
        let anchor = row.selector.native.as_ref().ok_or("light anchor")?;
        assert_eq!(anchor.ordinal, 0);
        tiles.push(anchor.position);
        anchors.push((anchor.position, anchor.appearance));
        for n in 1..=5 {
            objects.push(find(&format!("/light-{kind}-{n}"))?);
        }
    }
    for row in objects.iter().chain(ponds.values()) {
        let prop = row.selector.native.as_ref().ok_or("native site")?;
        tiles.push(west(prop.position));
        if prop.ordinal == 0 {
            tiles.push(prop.position);
            anchors.push((prop.position, prop.appearance));
            continue;
        }
        // Non-interactive layers below the selected fixture object.
        for _ in 1..prop.ordinal {
            props.push((prop.position, 2516, Default::default()));
        }
        props.push((prop.position, prop.appearance, Default::default()));
    }
    let (x, y, floor) = chest.position;
    let book_site = Position { x, y, floor };
    tiles.extend([west(book_site), west(west(book_site))]);
    props.push((
        book_site,
        chest.appearance,
        oteryn_world_bundle::sector::Attrs {
            unique: (chest.unique != 0).then_some(chest.unique),
            ..Default::default()
        },
    ));
    let world = journey_world(&tiles, &props, &anchors, camp)?;
    run(async |admin| {
        assert!(
            admin == configured_admin,
            "fixture must use the configured PostgreSQL route"
        );
        let h = Harness::create_with_admission_seed(admin, "threatened_dreams_hunt", false, false)
            .await?;
        {
            prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let mut deps = Dependencies::new()?;
            let (controller, activated) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    deps.admitted.world_id,
                    "content-1",
                )?;
            let generation = controller.active().ok_or("generation")?;
            let cells = world
                .movement_cells(activated.qualified_room().movement_cells())
                .map_err(debug)?;
            let pin = ChannelContentPin::from_activation(
                deps.admitted.world_id,
                1,
                generation.identity().server_artifact_digest(),
                generation.identity().client_artifact_digest(),
                activated.frame_binding().digest(),
                world.map_revision_digest(),
                (
                    i32::from(trigger.x),
                    i32::from(trigger.y),
                    -i16::from(trigger.floor),
                ),
            );
            let room = activated
                .qualified_room()
                .bundle_view(
                    cells.clone(),
                    activated.frame_binding().digest(),
                    world.map_revision_digest(),
                    crate::content::NativeEntryStart {
                        x: i32::from(trigger.x),
                        y: i32::from(trigger.y),
                        floor: -i16::from(trigger.floor),
                    },
                )
                .ok_or("poacher bundle room")?;
            let mut runtime = ChannelRuntimeV1::from_committed_assignment(
                deps.admitted.world_id,
                deps.admitted.channel_id,
                crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
                1,
                1,
                1,
                "runtime-scope-assignment:1",
                32,
                pin,
            )
            .map_err(debug)?;
            runtime.use_classic_creature_deaths().map_err(debug)?;
            let reservation = runtime
                .reserve_fresh_session(deps.admitted.game_session_id)
                .map_err(debug)?;
            deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
            let origin = local(trigger);
            runtime
                .initialize_pinned_test_position(deps.actor, origin)
                .map_err(debug)?;
            deps.runtime = tokio::sync::Mutex::new(runtime);
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(generation);
            owner.movement_cells = (&cells).into();
            owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&room));
            owner.quest_catalogue = Some(std::sync::Arc::new(loaded.catalogue().clone()));
            {
                let journal =
                    oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&loaded)?;
                owner.quest_log_content = Some(
                    crate::gameplay_transport::quest_log::QuestLogLines::new(journal.content)
                        .ok_or("Feyrist journal line bounds")?,
                );
            }
            let mut admitted = deps.admitted;
            admitted.first_entry = FirstEntryOutcome::Positioned;
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                owner.offered_capabilities(),
                &[
                    oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
                    oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
                    oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
                    oteryn_protocol_oteryn::world_object::CAPABILITY_ITEM_USE_V1,
                    oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
                    oteryn_protocol_oteryn::quest_log::CAPABILITY_QUEST_LOG_V1,
                ],
            )
            .ok_or("poacher item-use capabilities")?;
            let fence = owner
                .current_quest_fence(admitted.game_session_id)
                .await
                .map_err(|()| "fence")?
                .ok_or("fence")?;
            admitted.item_fence = Some(fence.item_fence());
            sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
            sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice()).bind(activated.frame_binding().digest().as_slice()).execute(&h.pool).await?;
            let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
            h.root
                .initialize_admission_equipment(
                    &authority,
                    &h.node,
                    &fence.item_fence(),
                    generation.identity().server_artifact_digest(),
                    fresh.operation(),
                )
                .await
                .map_err(debug)?;
            let native = generation.native_gameplay().ok_or("native")?;
            let template = crate::durability::starter_grant::StarterTemplate {
                definition: crate::durability::item_mint::TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..crate::durability::starter_grant::StarterTemplate::main()
            };
            h.root
                .grant_starter_items(
                    &authority,
                    &h.node,
                    &fence.item_fence(),
                    &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
                    &template,
                )
                .await
                .map_err(debug)?;
            owner.admit_progression_session(&mut admitted).await;
            deps.initialize(&owner).await;
            owner.admit_quest_session(&admitted).await;

            let pos = |i: u16| Position {
                x: camp.x - 2 + i % 5,
                y: camp.y + 1 + i / 5,
                ..camp
            };
            let [
                alkestios,
                ahmet,
                ikassis,
                wolf,
                irmana,
                swan,
                tereban,
                tooth,
                tree,
                grumpy,
                maelyrra,
                aurita,
                dancing,
                taegen,
                valindara,
                rowenna,
            ] = install_positions(
                &owner,
                &admitted,
                [
                    quest::ALKESTIOS,
                    "oteryn:npc.ahmet",
                    "oteryn:npc.ikassis",
                    "oteryn:npc.ghostly_wolf",
                    "oteryn:npc.irmana",
                    "oteryn:npc.a_swan",
                    "oteryn:npc.tereban",
                    "oteryn:npc.tooth_fairy",
                    "oteryn:npc.tired_tree",
                    "oteryn:npc.grumpy_stone",
                    "oteryn:npc.maelyrra",
                    "oteryn:npc.aurita",
                    "oteryn:npc.dancing_fairy",
                    "oteryn:npc.taegen",
                    "oteryn:npc.valindara",
                    "oteryn:npc.rowenna",
                ],
                [
                    pos(0),
                    pos(1),
                    pos(2),
                    pos(3),
                    pos(4),
                    pos(5),
                    pos(6),
                    south(west(MOSAIC)),
                    south(MOSAIC),
                    Position {
                        y: MOSAIC.y - 1,
                        ..MOSAIC
                    },
                    south(home),
                    west(home),
                    west(south(home)),
                    south(south(home)),
                    west(south(south(home))),
                    pos(7),
                ],
            )
            .await?;
            let session = admitted.game_session_id;
            let actor = admitted.runtime_actor.ok_or("actor")?;
            // The animal chapter uses the same NPC conversations across distant towns.
            let mut command = 2100;
            macro_rules! say {
                ($npc:expr, $($word:literal),+) => {{
                    $(command+=1;talk(&mut owner,&admitted,$npc,command,$word).await?;)+
                }}
            }
            macro_rules! stage {
                ($expected:expr) => {
                    assert_eq!(
                        progress(&owner, &admitted, &authority, quest::ANIMALS).await?,
                        $expected
                    )
                };
            }
            stage!(0);
            say!(alkestios, "hi", "mission", "no");
            stage!(0);
            say!(alkestios, "mission", "no");
            stage!(0);
            say!(alkestios, "hi", "mission", "yes");
            stage!(1);
            let (x, y, floor) = chest.position;
            assert_eq!(
                use_site(&mut owner, &admitted, Position { x, y, floor }, 2203).await?,
                UseDisposition::Committed
            );
            assert_eq!(quantity(&h, BOOK).await?, 1);
            supply(&owner, &admitted, camp, PLATINUM, 50, 1).await?;
            say!(ahmet, "hi", "book", "yes");
            stage!(2);
            assert_eq!(quantity(&h, PLATINUM).await?, 0);
            assert_eq!(quantity(&h, DOCTORED).await?, 1);
            assert_eq!(quantity(&h, BOOK).await?, 0);
            assert_eq!(
                use_tool(&mut owner, &mut admitted, DOCTORED, table, 1).await?,
                UseDisposition::Committed
            );
            stage!(3);
            assert_eq!(quantity(&h, BOOK).await?, 0);
            assert_eq!(quantity(&h, DOCTORED).await?, 0);
            say!(alkestios, "hi", "mission", "yes");
            stage!(4);
            say!(ikassis, "hi", "mission", "yes");
            stage!(5);
            assert_eq!(quantity(&h, TALISMAN).await?, 1);
            say!(wolf, "hi", "mission", "yes");
            stage!(6);
            relocate(&owner, actor, session, south(tent)).await?;
            step(&mut owner, &mut admitted, 0, -1).await?;
            stage!(7);
            let notes =
                oteryn_protocol_oteryn::world_object::encode_use_intent(&target(&owner, bones, 2)?)
                    .map_err(debug)?;
            let id = admitted.continuity.next_command_id;
            assert_eq!(
                decode_use_result(&wire(&owner, &mut admitted, id, 2, notes).await?)
                    .map_err(debug)?,
                UseDisposition::Committed
            );
            assert_eq!(quantity(&h, NOTES).await?, 1);
            relocate(&owner, actor, session, camp).await?;
            supply(&owner, &admitted, camp, PLATINUM, 10, 2).await?;
            say!(irmana, "hi", "fur", "yes");
            stage!(8);
            assert_eq!(quantity(&h, PLATINUM).await?, 0);
            assert_eq!(quantity(&h, FUR).await?, 1);
            say!(wolf, "hi", "mission");
            relocate(&owner, actor, session, west(stone)).await?;
            assert_eq!(
                use_tool(&mut owner, &mut admitted, FUR, stone, 1).await?,
                UseDisposition::Committed
            );
            stage!(9);
            assert_eq!(quantity(&h, FUR).await?, 0);
            relocate(&owner, actor, session, camp).await?;
            say!(wolf, "hi", "whelp");
            stage!(10);
            say!(ikassis, "hi", "mission");
            stage!(11);
            say!(swan, "hi", "mission", "yes");
            stage!(12);
            say!(tereban, "hi", "cloak");
            stage!(13);
            for (index, feather) in feathers.iter().enumerate() {
                relocate(
                    &owner,
                    actor,
                    session,
                    south(feather.selector.position.ok_or("feather")?),
                )
                .await?;
                step(&mut owner, &mut admitted, 0, -1).await?;
                assert_eq!(
                    quantity(&h, "oteryn:item.tibia.i25244").await?,
                    i64::try_from(index + 1)?
                );
            }
            // The return checks all five personal flags at stage 13 and advances directly to 15.
            stage!(13);
            relocate(&owner, actor, session, camp).await?;
            say!(swan, "hi", "mission");
            assert_eq!(quantity(&h, "oteryn:item.tibia.i25244").await?, 0);
            stage!(15);
            say!(alkestios, "hi", "mission");
            stage!(16);
            for (index, shrine) in shrines.iter().enumerate() {
                let gem = &shrine.item_on_target.as_ref().ok_or("gem")?.item;
                let site = shrine.selector.position.ok_or("shrine")?;
                supply(&owner, &admitted, camp, gem, 1, 3 + u64::try_from(index)?).await?;
                relocate(&owner, actor, session, west(site)).await?;
                assert_eq!(
                    use_tool(
                        &mut owner,
                        &mut admitted,
                        gem,
                        site,
                        u8::try_from(shrine.selector.ordinal.ok_or("ordinal")?)?
                    )
                    .await?,
                    UseDisposition::Committed
                );
                assert_eq!(
                    at(&owner, &admitted).await?,
                    shrine.teleport.ok_or("landing")?
                );
                assert_eq!(quantity(&h, gem).await?, 0);
                relocate(&owner, actor, session, camp).await?;
            }
            // Crystal 201189f8 npc/rowenna.lua:117 and the Fandom Tooth Fairy transcript.
            say!(rowenna, "hi");
            let clue = talk(&mut owner, &admitted, rowenna, 2196, "child").await?;
            assert!(clue.iter().any(|s| s.contains("two children")), "{clue:?}");
            earn_and_claim_treasure(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
                [tooth, tree, grumpy],
            )
            .await?;
            trade_collected_teeth(&mut owner, &admitted, &h, tooth).await?;
            super::questpc7_native_deaths_fixtures::prepare_native_hunter(&owner, &admitted)
                .await?;
            relocate(&owner, actor, session, home).await?;
            say!(maelyrra, "hi", "mission", "yes");
            let phase = facts["nightmare"].as_str().ok_or("hunt track")?;
            assert_eq!(progress(&owner, &admitted, &authority, phase).await?, 1);
            let monsters = [
                "oteryn:creature.enfeebled_silencer",
                "oteryn:creature.weakened_frazzlemaw",
            ];
            for n in 0..total {
                relocate(
                    &owner,
                    actor,
                    session,
                    west(hunting_ground(u16::try_from(n)?)),
                )
                .await?;
                if n % 25 == 0 {
                    eprintln!("Nightmare hunt {n}/{total}");
                }
                super::creature_death_fixtures::death(
                    &owner,
                    &admitted,
                    monsters[(n % 2) as usize],
                    3000 + n,
                )
                .await?;
            }
            relocate(&owner, actor, session, home).await?;
            for counter in quest::NIGHTMARE_KILL_COUNTS {
                assert_eq!(
                    progress(&owner, &admitted, &authority, counter).await?,
                    i64::try_from(total / 2)?
                );
            }
            say!(maelyrra, "hi", "mission", "yes");
            assert_eq!(
                progress(&owner, &admitted, &authority, phase).await?,
                1,
                "Kroazur still lives"
            );
            step_east(&mut owner, &mut admitted).await?;
            assert_eq!(at(&owner, &admitted).await?, player.to);
            let defender = owner
                .runtime
                .lock()
                .await
                .positioned_melee_census()
                .map_err(debug)?
                .into_iter()
                .find(|(_, at, session)| session.is_none() && at.position() == local(boss.position))
                .ok_or("Kroazur spawn")?
                .0;
            relocate(&owner, actor, session, west(boss.position)).await?;
            super::questpc7_native_deaths_fixtures::lethal_creature(
                &owner,
                &admitted,
                defender,
                4000,
                &boss.creature,
            )
            .await?;
            assert_eq!(
                progress(
                    &owner,
                    &admitted,
                    &authority,
                    facts["kroazur_kill"].as_str().ok_or("boss track")?
                )
                .await?,
                1
            );
            relocate(&owner, actor, session, west(portal.position)).await?;
            step_east(&mut owner, &mut admitted).await?;
            assert_eq!(at(&owner, &admitted).await?, exit.teleport.ok_or("return")?);
            relocate(&owner, actor, session, home).await?;
            say!(maelyrra, "hi", "mission", "yes");
            assert_eq!(progress(&owner, &admitted, &authority, phase).await?, 2);
            say!(maelyrra, "yes");
            assert_eq!(progress(&owner, &admitted, &authority, phase).await?, 3);
            eprintln!(
                "PostgreSQL earned Feyrist, treasure, teeth and {total} nightmare kills plus Kroazur"
            );

            let fairies = facts["fairies"].as_str().ok_or("fairies track")?;
            let sword = "oteryn:item.tibia.i3276";
            supply(&owner, &admitted, home, sword, 1, 4099).await?;
            for n in 1..=5 {
                let fairy = find(&format!("/fairy-release-{n}"))?
                    .selector
                    .native
                    .as_ref()
                    .ok_or("fairy")?;
                relocate(&owner, actor, session, west(fairy.position)).await?;
                assert_eq!(
                    use_tool(&mut owner, &mut admitted, sword, fairy.position, 1).await?,
                    UseDisposition::Committed
                );
                assert_eq!(
                    use_site(&mut owner, &admitted, fairy.position, 4100 + n).await?,
                    UseDisposition::Committed
                );
                assert_eq!(
                    progress(&owner, &admitted, &authority, fairies).await?,
                    i64::try_from(n)?
                );
            }
            let stump = find("/dark-moon-mirror")?
                .selector
                .native
                .as_ref()
                .ok_or("mirror stump")?;
            relocate(&owner, actor, session, west(stump.position)).await?;
            assert_eq!(
                use_site(&mut owner, &admitted, stump.position, 4110).await?,
                UseDisposition::Committed
            );
            assert_eq!(quantity(&h, "oteryn:item.tibia.i25729").await?, 1);
            relocate(&owner, actor, session, home).await?;
            say!(maelyrra, "hi", "mission", "yes");
            assert_eq!(progress(&owner, &admitted, &authority, phase).await?, 4);
            say!(maelyrra, "yes");
            assert_eq!(progress(&owner, &admitted, &authority, phase).await?, 5);
            let couple = facts["couple"].as_str().ok_or("couple track")?;
            say!(aurita, "hi", "mission", "yes");
            assert_eq!(progress(&owner, &admitted, &authority, couple).await?, 1);
            say!(dancing, "hi", "fishtail");
            let instrument = "oteryn:item.tibia.i2953";
            supply(&owner, &admitted, home, instrument, 1, 4200).await?;
            relocate(&owner, actor, session, pipes).await?;
            assert_eq!(
                use_tool(&mut owner, &mut admitted, instrument, pipes, 0).await?,
                UseDisposition::Committed
            );
            assert_eq!(quantity(&h, instrument).await?, 1);
            assert_eq!(quantity(&h, "oteryn:item.tibia.i25782").await?, 1);
            assert_eq!(progress(&owner, &admitted, &authority, couple).await?, 2);
            relocate(&owner, actor, session, home).await?;
            say!(aurita, "hi", "mission");
            assert_eq!(quantity(&h, "oteryn:item.tibia.i25782").await?, 0);
            assert_eq!(progress(&owner, &admitted, &authority, couple).await?, 3);
            say!(taegen, "hi", "mission");
            assert_eq!(quantity(&h, "oteryn:item.tibia.i25782").await?, 0);
            assert_eq!(progress(&owner, &admitted, &authority, couple).await?, 3);
            relocate(&owner, actor, session, west(herb)).await?;
            harvest(&mut owner, &mut admitted, herb).await?;
            assert_eq!(quantity(&h, "oteryn:item.tibia.i5953").await?, 1);
            relocate(&owner, actor, session, home).await?;
            // Fandom, An Unlikely Couple transcript. The second "mission" asks for the herb.
            say!(taegen, "hi", "mission", "yes");
            assert_eq!(quantity(&h, "oteryn:item.tibia.i5953").await?, 0);
            assert_eq!(progress(&owner, &admitted, &authority, couple).await?, 4);
            let gems = [
                "oteryn:item.tibia.i675",
                "oteryn:item.tibia.i676",
                "oteryn:item.tibia.i677",
                "oteryn:item.tibia.i678",
            ];
            for (n, gem) in gems.iter().enumerate() {
                supply(&owner, &admitted, home, gem, 2, 4210 + u64::try_from(n)?).await?;
            }
            say!(taegen, "sun catcher", "yes");
            for gem in gems {
                assert_eq!(quantity(&h, gem).await?, 0);
            }
            say!(aurita, "hi", "starlight vial");
            say!(maelyrra, "hi", "mission", "yes");
            assert_eq!(progress(&owner, &admitted, &authority, phase).await?, 6);
            for (kind, empty, charged, _, minute) in LIGHTS {
                let place = site(&format!("/light-{kind}-gather"))?;
                relocate(&owner, actor, session, place).await?;
                assert_eq!(quantity(&h, empty).await?, 1);
                light(&mut owner, &mut admitted, empty, place, 0, minute).await?;
                assert_eq!(quantity(&h, charged).await?, 1);
            }
            relocate(&owner, actor, session, home).await?;
            say!(maelyrra, "hi", "mission", "yes");
            assert_eq!(progress(&owner, &admitted, &authority, phase).await?, 7);
            for (kind, empty, charged, _, minute) in LIGHTS {
                for n in 1..=5 {
                    let prop = find(&format!("/light-{kind}-{n}"))?
                        .selector
                        .native
                        .as_ref()
                        .ok_or("barrier site")?;
                    relocate(&owner, actor, session, west(prop.position)).await?;
                    light(
                        &mut owner,
                        &mut admitted,
                        charged,
                        prop.position,
                        prop.ordinal,
                        minute,
                    )
                    .await?;
                }
                assert_eq!(quantity(&h, charged).await?, 0);
                assert_eq!(quantity(&h, empty).await?, 1);
            }
            relocate(&owner, actor, session, home).await?;
            say!(maelyrra, "hi", "mission", "yes");
            assert_eq!(progress(&owner, &admitted, &authority, phase).await?, 8);
            assert_eq!(quantity(&h, "oteryn:item.tibia.i25780").await?, 1);
            for (kind, empty, _, permanent, minute) in LIGHTS {
                let place = site(&format!("/light-{kind}-permanent"))?;
                relocate(&owner, actor, session, place).await?;
                light(&mut owner, &mut admitted, empty, place, 0, minute).await?;
                assert_eq!(quantity(&h, empty).await?, 0);
                assert_eq!(quantity(&h, permanent).await?, 1);
            }
            relocate(&owner, actor, session, home).await?;
            say!(valindara, "hi", "swan cloak");
            let pond_clock = h.root.scoped_test_quest_clock(1_700_000_000)?;
            // Each pond mints a separate stack. Store them in the 24-slot Blossom Bag.
            use crate::gameplay_transport::{
                item_move::{LoopMoveResult, LoopTarget},
                item_view::ItemKey,
            };
            let bag: Vec<u8> = sqlx::query_scalar(
                "SELECT uuid_send(item_instance_id) FROM game_item_instances
                 WHERE lifecycle=1 AND definition_production_key='oteryn:item.tibia.i25780'",
            )
            .fetch_one(&h.pool)
            .await?;
            let bag = ItemKey::Instance(bag.as_slice().try_into()?);
            for n in 0..20 {
                if n == 8 || n == 16 {
                    h.root.advance_test_quest_clock(72000)?;
                }
                let prop = ponds
                    .values()
                    .nth(n % 8)
                    .and_then(|row| row.selector.native.as_ref())
                    .ok_or("pond")?;
                relocate(&owner, actor, session, west(prop.position)).await?;
                crate::gameplay_transport::quest_callbacks::threatened_dreams::LIGHT_TEST_TIME
                    .scope(
                        720 * crate::world_clock::TIBIAN_MINUTE_MS,
                        step_east(&mut owner, &mut admitted),
                    )
                    .await?;
                assert_eq!(at(&owner, &admitted).await?, prop.position);
                assert_eq!(
                    quantity(&h, "oteryn:item.tibia.i26181").await?,
                    i64::try_from(5 * (n + 1))?
                );
                let stack: Vec<u8> = sqlx::query_scalar(
                    "SELECT uuid_send(i.item_instance_id) FROM game_item_instances i
                     JOIN game_item_container_entries e USING(item_instance_id)
                     JOIN game_item_container_slots s ON s.item_instance_id=e.parent_item_instance_id
                     WHERE i.lifecycle=1 AND i.definition_production_key='oteryn:item.tibia.i26181'"
                ).fetch_one(&h.pool).await?;
                owner.clock_origin -= std::time::Duration::from_secs(2);
                assert_eq!(
                    super::quest_collect_owed_fixtures::move_item(
                        &owner,
                        actor,
                        admitted.item_fence.ok_or("feather fence")?,
                        5000 + u64::try_from(n)?,
                        stack.as_slice().try_into()?,
                        LoopTarget::Container(bag)
                    )
                    .await,
                    LoopMoveResult::Committed,
                    "store pond collection {n}"
                );
            }
            relocate(&owner, actor, session, home).await?;
            drop(pond_clock);
            say!(valindara, "hi", "swan cloak", "yes");
            assert_eq!(quantity(&h, "oteryn:item.tibia.i26181").await?, 0);
            assert_eq!(quantity(&h, "oteryn:item.tibia.i25779").await?, 0);
            super::classic_quests_fixtures::age_quest_track(
                &h,
                "oteryn:quest-progress/threatened-dreams/cloak-started",
                72_000,
            )
            .await?;
            owner.refresh_quest_session(session, false).await;
            say!(valindara, "hi", "cloak");
            assert_eq!(quantity(&h, "oteryn:item.tibia.i26181").await?, 0);
            assert_eq!(quantity(&h, "oteryn:item.tibia.i25779").await?, 1);
            eprintln!(
                "PostgreSQL earned the Blossom Bag, all three permanent lights and the Swan Feather Cloak"
            );
        }
        h.cleanup().await
    })
}

async fn supply(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    position: Position,
    item: &str,
    count: u16,
    ordinal: u64,
) -> TestResult {
    input_item(
        owner,
        admitted.item_fence.ok_or("item fence")?,
        &Offering {
            position,
            item: item.into(),
            count,
        },
        ordinal,
        true,
    )
    .await
}

pub(super) async fn use_tool(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    item: &str,
    site: Position,
    ordinal: u8,
) -> TestResult<UseDisposition> {
    owner.clock_origin -= std::time::Duration::from_secs(2);
    let definition = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|n| n.item_index())
        .and_then(|i| i.definition_ref("Item", item, "definition-r1"))
        .ok_or("tool definition")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(definition),
        use_with: None,
        use_with_map_item: if ordinal == 0 {
            None
        } else {
            Some(MapUseTarget::Object(target(owner, site, ordinal)?))
        },
        use_with_position: None,
    })
    .map_err(debug)?;
    let id = admitted.continuity.next_command_id;
    decode_use_result(&wire(owner, admitted, id, 2, payload).await?).map_err(debug)
}
async fn earn_and_claim_treasure(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    authority: &crate::durability::character_authority::ReconciledCharacterAuthority<'_, '_>,
    [tooth_fairy, tree, stone]: [EntityRef; 3],
) -> TestResult {
    use super::quest_world_callbacks_fixtures::native_journal_description_and_resume;
    use super::rust_lottery_fixtures::exchange;
    use fairy_treasure::{
        COMPLETE_MAP, MAP_PARTS, MOSAIC, RAKE, STONE_TRACK, deliver_tooth_fairy_presents,
        earn_map_fragments, use_site,
    };

    let actor = admitted.runtime_actor.ok_or("actor")?;
    let session = admitted.game_session_id;
    relocate(owner, actor, session, west(MOSAIC)).await?;
    for part in MAP_PARTS {
        assert_eq!(
            quantity(h, part).await?,
            0,
            "a fresh journey owns no fragments"
        );
    }
    assert_ne!(
        use_site(owner, admitted, MOSAIC, 2380).await?,
        UseDisposition::Committed
    );
    deliver_tooth_fairy_presents(owner, admitted, authority, h, tooth_fairy).await?;

    // Fandom Threatened Dreams Quest/Spoiler, The Tooth Fairy, after returning the milk teeth.
    let hint = talk(owner, admitted, tooth_fairy, 2283, "parts").await?;
    assert!(hint.iter().any(|s| s.contains("Carlin")), "{hint:?}");
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "rake fence")?
        .ok_or("rake fence")?;
    input_item(
        owner,
        fence.item_fence(),
        &Offering {
            position: west(MOSAIC),
            item: RAKE.into(),
            count: 1,
        },
        11,
        true,
    )
    .await?;
    earn_map_fragments(owner, admitted, h, authority, [tree, stone]).await?;
    for part in MAP_PARTS {
        assert_eq!(
            quantity(h, part).await?,
            1,
            "each fragment was earned on this character"
        );
    }
    let part = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", MAP_PARTS[0], "definition-r1"))
        .ok_or("carried map fragment")?;
    let assemble = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    let command = admitted.continuity.next_command_id;
    let (session, disposition, _) =
        exchange(owner, *admitted, command, &assemble, Some(part), None).await?;
    *admitted = session;
    assert_eq!(disposition, UseDisposition::Committed);
    for part in MAP_PARTS {
        assert_eq!(quantity(h, part).await?, 0);
    }
    assert_eq!(quantity(h, COMPLETE_MAP).await?, 1);
    assert_eq!(progress(owner, admitted, authority, STONE_TRACK).await?, 4);

    assert_eq!(
        use_site(owner, admitted, MOSAIC, 2381).await?,
        UseDisposition::Committed
    );
    assert_eq!(
        use_site(owner, admitted, MOSAIC, 2382).await?,
        UseDisposition::Rejected
    );
    assert_eq!(progress(owner, admitted, authority, STONE_TRACK).await?, 5);
    for (item, count) in [
        ("oteryn:item.tibia.i24390", 5),
        ("oteryn:item.tibia.i25698", 1),
        ("oteryn:item.tibia.i25737", 5),
    ] {
        assert_eq!(quantity(h, item).await?, count);
    }
    let journal = native_journal_description_and_resume(
        owner,
        admitted,
        "Threatened Dreams Quest",
        "Beset Stones",
        true,
    )
    .await?;
    assert!(
        journal.to_ascii_lowercase().contains("treasure"),
        "{journal:?}"
    );
    Ok(())
}

fn source_callbacks<'a>(
    callbacks: &'a [oteryn_gameplay_quests::quest::world_callbacks::Callback],
    stem: &str,
) -> Vec<&'a oteryn_gameplay_quests::quest::world_callbacks::Callback> {
    callbacks
        .iter()
        .filter(|callback| {
            callback
                .key
                .strip_prefix("oteryn:quest-callback/authored-threatened-dreams/")
                .is_some_and(|key| key.starts_with(stem))
        })
        .collect()
}

const fn south(site: Position) -> Position {
    Position {
        y: site.y + 1,
        ..site
    }
}

const fn west(site: Position) -> Position {
    Position {
        x: site.x - 1,
        ..site
    }
}

async fn step_east(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    use oteryn_protocol_oteryn::world_spatial::{
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, encode_step_intent,
    };
    owner.clock_origin -= std::time::Duration::from_secs(2);
    wire(
        owner,
        admitted,
        admitted.continuity.next_command_id,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        encode_step_intent(StepDirection::East),
    )
    .await?;
    Ok(())
}

const COLLECTION_TEETH: [&str; 6] = [
    "oteryn:item.tibia.i10196",
    "oteryn:item.tibia.i22649",
    "oteryn:item.tibia.i9685",
    "oteryn:item.tibia.i5893",
    "oteryn:item.tibia.i10275",
    "oteryn:item.tibia.i22052",
];
const WHITE_PEARL: &str = "oteryn:item.tibia.i3026";
const TOOTHFAIRY_ASSISTANT: &str = "oteryn:achievement/toothfairy_assistant";

async fn trade_collected_teeth(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    tooth_fairy: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
) -> TestResult {
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "tooth collection fence")?
        .ok_or("tooth collection fence")?;
    talk(owner, admitted, tooth_fairy, 2400, "hi").await?;
    talk(owner, admitted, tooth_fairy, 2401, "cause").await?;
    for (index, tooth) in COLLECTION_TEETH[..5].iter().enumerate() {
        input_item(
            owner,
            fence.item_fence(),
            &Offering {
                position: west(MOSAIC),
                item: (*tooth).into(),
                count: 1,
            },
            2410 + u64::try_from(index)?,
            true,
        )
        .await?;
    }
    talk_expecting(
        owner,
        admitted,
        tooth_fairy,
        2420,
        "werewolf",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    for tooth in &COLLECTION_TEETH[..5] {
        assert_eq!(
            quantity(h, tooth).await?,
            1,
            "a short collection consumes nothing"
        );
    }
    assert_eq!(quantity(h, WHITE_PEARL).await?, 0);

    input_item(
        owner,
        fence.item_fence(),
        &Offering {
            position: west(MOSAIC),
            item: COLLECTION_TEETH[5].into(),
            count: 1,
        },
        2421,
        true,
    )
    .await?;
    talk(owner, admitted, tooth_fairy, 2422, "yes").await?;
    assert_eq!(
        quantity(h, WHITE_PEARL).await?,
        0,
        "yes cannot trade unnamed teeth"
    );
    const TRADES: [(&str, usize); 6] = [
        ("shark", 1),
        ("werewolf", 5),
        ("orc", 0),
        ("carrion worm", 4),
        ("behemoth", 3),
        ("vampire", 2),
    ];
    for (n, (keyword, index)) in TRADES.into_iter().enumerate() {
        let command = 2430 + u64::try_from(n)? * 2;
        let earned = i64::try_from(n)? + 1;
        assert_eq!(quantity(h, COLLECTION_TEETH[index]).await?, 1);
        talk(owner, admitted, tooth_fairy, command, keyword).await?;
        assert_eq!(quantity(h, COLLECTION_TEETH[index]).await?, 0);
        assert_eq!(quantity(h, WHITE_PEARL).await?, earned);
        talk_expecting(
            owner,
            admitted,
            tooth_fairy,
            command + 1,
            keyword,
            NpcIntentDisposition::Rejected,
        )
        .await?;
        assert_eq!(quantity(h, WHITE_PEARL).await?, earned);
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1",
        )
        .bind(TOOTHFAIRY_ASSISTANT)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(count, i64::from(n + 1 == TRADES.len()));
    }
    assert_eq!(
        quantity(h, WHITE_PEARL).await?,
        6,
        "the complete collection earns six pearls"
    );
    for tooth in COLLECTION_TEETH {
        assert_eq!(quantity(h, tooth).await?, 0);
    }
    let achievements: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1",
    )
    .bind(TOOTHFAIRY_ASSISTANT)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(achievements, 1);
    let collection =
        "oteryn:quest-progress/quest/u11_40/threatened_dreams/mission04/teeth_collection";
    let collected: i64 =
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(collection)
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(collected, 2);
    Ok(())
}

// Empty, charged and permanent identities are independently checked against the rewards.
const LIGHTS: [(&str, &str, &str, &str, u64); 3] = [
    (
        "moon",
        "oteryn:item.tibia.i25729",
        "oteryn:item.tibia.i25730",
        "oteryn:item.tibia.i25975",
        0,
    ),
    (
        "star",
        "oteryn:item.tibia.i25731",
        "oteryn:item.tibia.i25732",
        "oteryn:item.tibia.i25976",
        0,
    ),
    (
        "sun",
        "oteryn:item.tibia.i25733",
        "oteryn:item.tibia.i25734",
        "oteryn:item.tibia.i25977",
        720,
    ),
];

async fn light(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    item: &str,
    place: Position,
    ordinal: u8,
    minute: u64,
) -> TestResult {
    let result = crate::gameplay_transport::quest_callbacks::threatened_dreams::LIGHT_TEST_TIME
        .scope(
            minute * crate::world_clock::TIBIAN_MINUTE_MS,
            use_tool(owner, admitted, item, place, ordinal),
        )
        .await?;
    assert_eq!(result, UseDisposition::Committed, "{item} at {place:?}");
    Ok(())
}

async fn harvest(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    position: Position,
) -> TestResult {
    use crate::map::view::MapFacts;
    use oteryn_protocol_oteryn::world_object::{WorldObjectTarget, encode_use_intent};
    let map = owner.bundle_map().ok_or("herb map")?;
    oteryn_gameplay_dispatch_quests::gameplay_transport::world_respawns::raven_herb::sync(
        map,
        Some(1170 * crate::world_clock::TIBIAN_MINUTE_MS),
    );
    let tile = crate::gameplay_transport::quest_callbacks::tile(position);
    let entries = map.facts.movement_items(tile);
    let [entry] = entries.as_slice() else {
        return Err("night bush".into());
    };
    let crate::map::view::EntrySource::Added(key) = entry.source else {
        return Err("world clock bush".into());
    };
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.get().to_be_bytes());
    let payload = encode_use_intent(&WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key.get()),
    })
    .map_err(debug)?;
    owner.clock_origin -= std::time::Duration::from_secs(2);
    let id = admitted.continuity.next_command_id;
    assert_eq!(
        decode_use_result(&wire(owner, admitted, id, 2, payload).await?).map_err(debug)?,
        UseDisposition::Committed
    );
    Ok(())
}

// Like catalogue_source_worlds, with specific ground (ordinal zero) for direct vessel use.
fn journey_world(
    cells: &[Position],
    props: &[(Position, u16, oteryn_world_bundle::sector::Attrs)],
    anchors: &[(Position, u16)],
    start: Position,
) -> TestResult<crate::map::boot::BundleWorld> {
    use oteryn_world_bundle::{bundle, sector};
    use std::collections::{BTreeMap, BTreeSet};
    let (bytes, mut pins) = crate::map::boot::tests::bundle();
    let mut data = bundle::read(&bytes)?;
    data.manifest.palette.truncate(1);
    let mut appearances = BTreeMap::new();
    let mut tiles = BTreeMap::<(i8, u16, u16), sector::Tile>::new();
    let ground = |p: oteryn_gameplay_quests::quest::world_callbacks::Position| sector::Tile {
        x: p.x,
        y: p.y,
        flags: 0,
        house: 0,
        zones: Vec::new(),
        items: vec![sector::Item {
            palette: 0,
            depth: 0,
            attrs: Default::default(),
        }],
    };
    for p in cells {
        tiles
            .entry((p.floor, p.y, p.x))
            .or_insert_with(|| ground(*p));
    }
    for (p, appearance, attrs) in props {
        let palette = if let Some(index) = appearances.get(appearance) {
            *index
        } else {
            let index = u32::try_from(data.manifest.palette.len())?;
            data.manifest.palette.push(bundle::PaletteEntry {
                key: format!("oteryn:terrain.tibia.i{appearance}"),
                family: bundle::Family::Terrain,
                id: index,
                terrain: Some(bundle::Terrain {
                    blocks_projectile: None,
                    kind: bundle::TerrainKind::Common,
                    walkable: None,
                    ground_speed: None,
                }),
            });
            appearances.insert(*appearance, index);
            index
        };
        tiles
            .entry((p.floor, p.y, p.x))
            .or_insert_with(|| ground(*p))
            .items
            .push(sector::Item {
                palette,
                depth: 0,
                attrs: attrs.clone(),
            });
    }
    for (p, appearance) in anchors {
        let palette = u32::try_from(data.manifest.palette.len())?;
        data.manifest.palette.push(bundle::PaletteEntry {
            key: format!("oteryn:terrain.tibia.i{appearance}"),
            family: bundle::Family::Terrain,
            id: palette,
            terrain: Some(bundle::Terrain {
                blocks_projectile: None,
                kind: bundle::TerrainKind::Ground,
                walkable: Some(true),
                ground_speed: Some(150),
            }),
        });
        tiles
            .get_mut(&(p.floor, p.y, p.x))
            .ok_or("gathering ground")?
            .items[0]
            .palette = palette;
    }
    let coordinates: Vec<_> = tiles.keys().copied().collect();
    data.manifest.world = bundle::Extent {
        min_x: coordinates
            .iter()
            .map(|(_, _, x)| *x)
            .min()
            .ok_or("source minimum x")?,
        min_y: coordinates
            .iter()
            .map(|(_, y, _)| *y)
            .min()
            .ok_or("source minimum y")?,
        max_x: coordinates
            .iter()
            .map(|(_, _, x)| *x)
            .max()
            .ok_or("source maximum x")?
            + 1,
        max_y: coordinates
            .iter()
            .map(|(_, y, _)| *y)
            .max()
            .ok_or("source maximum y")?
            + 1,
        floors: coordinates
            .iter()
            .map(|(floor, _, _)| *floor)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect(),
    };
    let mut grouped = BTreeMap::<(i8, u16, u16), Vec<sector::Tile>>::new();
    for ((floor, y, x), tile) in tiles {
        grouped
            .entry((floor, y / 32, x / 32))
            .or_default()
            .push(tile);
    }
    let sectors: Vec<_> = grouped
        .into_iter()
        .map(|((floor, sy, sx), tiles)| bundle::Sector {
            floor,
            sx,
            sy,
            tiles,
        })
        .collect();
    let bytes = oteryn_world_bundle::writer::write(&data.manifest, &sectors, &Default::default())?;
    pins.digest = bundle::read(&bytes)?.digest;
    let base = crate::map::load(&bytes, &pins).map_err(super::fixture::debug)?;
    crate::map::boot::boot(
        &bytes,
        &crate::map::boot::BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start: crate::map::overlay::TilePos {
                x: start.x,
                y: start.y,
                floor: start.floor,
            },
        },
        crate::foundation::WorldId::decode(&super::fixture::id(42))
            .map_err(super::fixture::debug)?,
        crate::foundation::ChannelId::decode(&super::fixture::id(43))
            .map_err(super::fixture::debug)?,
        |key| crate::map::boot::native_item_definition(None, key),
    )
    .map_err(super::fixture::debug)
}
