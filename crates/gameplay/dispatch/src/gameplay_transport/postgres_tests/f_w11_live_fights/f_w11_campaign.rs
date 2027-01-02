use super::super::{
    Dependencies, activity_runtime_fixtures, admitted_wire_fixtures, boss_activity_fixtures,
    boss_encounter_fixtures, house_transfer_fixtures, item_look_fixtures, kill_reward_e2e_fixtures,
    m01b_explore_fixtures::koshei::relocate,
    rotten_blood_progression_fixtures, soul_war_fixtures,
    srx3_native_source_cast_fixtures::{
        NATIVE_TURN_TIMEOUT, NativeOwnerClock, drain_source_death, next_native_melee_deadline,
        settle_monster_melee_at_until,
    },
    srx3_soul_war_world_fixture_fixtures,
};
use super::*;
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::connection::{ControlLossResult, FreshAdmissionAuthority};
use crate::map::overlay::TilePos;
use crate::map::view::{EntrySource, MapFacts, compose_tile};
use oteryn_client_ui::boss_encounter::panel_text;
use oteryn_gameplay_encounters::bosses::goshnars_greed as greed;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::{
    cyclopedia_character as cyclopedia_wire, decode_snapshot_body, decode_snapshot_chunk_framing,
    item_view, npc_service, world_object,
};
use std::time::Duration;

const ASPECT: &str = "oteryn:creature.aspect_of_power";
const PURPLE: &str = "oteryn:creature.goshnar_s_megalomania_purple";
const GREEN: &str = "oteryn:creature.goshnar_s_megalomania_green";
const OUTFIT: &str = "oteryn:outfit.decaying_defender";
const CHEST: Position = Position {
    x: 33620,
    y: 31400,
    floor: -10,
};

// Current Tibia: https://tibia.fandom.com/wiki/Soul_War_Quest/Spoiler
// Boss pages pin the 550,000 HP of the first five fights and 620,000 HP per
// Megalomania form. Crystal 201189f8 has 300,000 HP for the first five.
const SOUL: &[Fight] = &[
    Fight {
        room: Room::GoshnarsMalice,
        boss: "oteryn:creature.goshnar_s_malice",
        health: 550_000,
        experience: 75_000,
    },
    Fight {
        room: Room::GoshnarsGreed,
        boss: "oteryn:creature.goshnar_s_greed",
        health: 550_000,
        experience: 150_000,
    },
    Fight {
        room: Room::GoshnarsSpite,
        boss: "oteryn:creature.goshnar_s_spite",
        health: 550_000,
        experience: 75_000,
    },
    Fight {
        room: Room::GoshnarsCruelty,
        boss: "oteryn:creature.goshnar_s_cruelty",
        health: 550_000,
        experience: 75_000,
    },
    Fight {
        room: Room::GoshnarsHatred,
        boss: "oteryn:creature.goshnar_s_hatred",
        health: 550_000,
        experience: 75_000,
    },
    Fight {
        room: Room::GoshnarsMegalomania,
        boss: GREEN,
        health: 620_000,
        experience: 3_000_000,
    },
];

// Current Tibia: https://tibia.fandom.com/wiki/Rotten_Blood_Quest/Spoiler
// Each child has 600,000 HP against Crystal's 350,000. Bakragore retains
// the donor's 660,000 HP and 15,000,000 XP.
const ROTTEN: &[Fight] = &[
    Fight {
        room: Room::Murcion,
        boss: "oteryn:creature.murcion",
        health: 600_000,
        experience: 3_250_000,
    },
    Fight {
        room: Room::Vemiath,
        boss: "oteryn:creature.vemiath",
        health: 600_000,
        experience: 3_250_000,
    },
    Fight {
        room: Room::Chagorz,
        boss: "oteryn:creature.chagorz",
        health: 600_000,
        experience: 3_250_000,
    },
    Fight {
        room: Room::Ichgahal,
        boss: "oteryn:creature.ichgahal",
        health: 600_000,
        experience: 3_250_000,
    },
    Fight {
        room: Room::Bakragore,
        boss: "oteryn:creature.bakragore",
        health: 660_000,
        experience: 15_000_000,
    },
];

#[test]
fn f_w11_soul_war_client_redraws_each_victory_and_keeps_one_chest_item_after_resume() -> TestResult
{
    campaign(
        true,
        "f_w11_soul_war_client_redraws_each_victory_and_keeps_one_chest_item_after_resume",
    )
}

#[test]
fn f_w11_rotten_blood_client_redraws_each_victory_and_keeps_one_outfit_after_resume() -> TestResult
{
    campaign(
        false,
        "f_w11_rotten_blood_client_redraws_each_victory_and_keeps_one_outfit_after_resume",
    )
}

fn campaign(soul: bool, name: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        reset();
        let fights = if soul { SOUL } else { ROTTEN };
        let start = lever(fights.first().ok_or("first fight")?.boss)?;
        let (scene, world, entry_pin) =
            srx3_soul_war_world_fixture_fixtures::source_world_with_bundle(
                MovementLocalPosition {
                    x: i32::from(start.x),
                    y: i32::from(start.y),
                    floor: -i16::from(start.floor),
                },
            )?;
        let active = scene.controller.active().ok_or("active World generation")?;
        let deps = Dependencies::with_content_and_capacity(
            scene.pin.clone(),
            scene.room.clone(),
            crate::spell::cast::v1_spell_book().map_err(debug)?,
            16,
        )?;
        let mut rooms = Vec::with_capacity(fights.len());
        for fight in fights {
            let raw = active
                .qualify_activity_source_room(&scene.room, fight.room)
                .map_err(debug)?;
            let room = crate::gameplay_transport::activity_runtime::source_bundle::qualify(
                &raw,
                fight.room,
                active,
                scene.pin.world_id(),
                deps.admitted.channel_id,
            )
            .map_err(|_| format!("pinned destination {:?}", fight.room))?;
            rooms.push((fight.room, room));
        }
        let h = Harness::create_quest_reward(admin, "f_w11_client_campaign", false).await?;
        let evidence = RecoverySource::start(&h).await?;
        house_transfer_fixtures::prepare_owned_session(&h).await?;
        let funds = [("oteryn:item.tibia.i3043", 100); 5];
        item_look_fixtures::seed_main_backpack(&h, if soul { &[] } else { &funds }).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut owner = deps.owner(&h, &authority);
        owner.evidence = &evidence.evidence;
        owner.active_generation = Some(active);
        owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&scene.room));
        let catalogue =
            oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                .map_err(debug)?;
        owner.quest_catalogue = Some(std::sync::Arc::new(catalogue.catalogue().clone()));
        let mut admitted = deps.admitted;
        for (stage, (kind, room)) in rooms.iter().enumerate() {
            owner
                .activity_runtimes
                .register_source_room(*kind, room)
                .map_err(|_| "register the campaign room")?;
            activity_runtime_fixtures::allocate_ready_instance(&h, 218 + u8::try_from(stage)?)
                .await?;
        }
        boss_activity_fixtures::issue_content_and_reset_with_runtime_pin(
            &h,
            &entry_pin,
            &scene.pin,
            world.map_revision(),
        )
        .await?;
        let mut supported = CAPABILITIES.to_vec();
        supported.extend([
            cyclopedia_wire::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
            cyclopedia_wire::gallery::owned::CAPABILITY,
            npc_service::CAPABILITY_NPC_SERVICE_V1,
        ]);
        supported.sort_unstable();
        admitted.continuity.selected_capabilities =
            crate::gameplay_transport::connection::fresh_capability_selection(&owner, &supported)
                .await
                .ok_or("campaign capabilities")?;
        prepare_player(&h, &owner, &mut admitted, 1999).await?;
        grant_access(&h, &owner, &mut admitted, soul).await?;
        if !soul {
            import_area_charges(&h, fights.first().ok_or("first fight")?.boss).await?;
        }

        let mut panel = BossEncounterPanel {
            selected: true,
            ..Default::default()
        };
        let origin = admitted.item_fence.ok_or("World fence")?.runtime_scope;
        for (index, fight) in fights.iter().enumerate() {
            play_room(&h, &owner, &mut admitted, &mut panel, fight, index).await?;
            assert_eq!(
                admitted.item_fence.ok_or("returned fence")?.runtime_scope,
                origin
            );
            check_redraw(
                &owner,
                &mut admitted,
                &mut panel,
                soul,
                index + 1,
                fights.len(),
            )
            .await?;
        }
        let item = if soul {
            Some(claim_chest(&h, &mut owner, &mut admitted).await?)
        } else {
            let grant = "oteryn:appearance-grant/quest/rotten-blood/decaying-defender-base";
            let rows: (i64, i64) = sqlx::query_as(
                "SELECT (SELECT count(*) FROM game_account_appearance_unlocks WHERE unlock_key=$1),
                        (SELECT count(*) FROM game_account_appearance_unlock_receipts WHERE unlock_key=$1)",
            )
            .bind(grant)
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(rows, (1, 1), "one durable outfit grant and receipt");
            None
        };

        assert_eq!(
            owner.lose_control(admitted, Duration::ZERO, None).await,
            ControlLossResult::Recorded
        );
        let token = RecoverySource::token(208)?;
        let mut resumed = house_transfer_fixtures::resume_same_session(
            &owner,
            admitted.game_session_id,
            &token,
            208,
            &supported,
        )
        .await?;
        assert_eq!(
            resumed.continuity.connection_generation,
            admitted.continuity.connection_generation + 1
        );
        if let Some(item) = item {
            check_chest_snapshot(&owner, &mut resumed, item).await?;
        } else {
            check_owned_outfit(&owner, &mut resumed).await?;
        }
        let mut reopened = BossEncounterPanel {
            selected: true,
            ..Default::default()
        };
        check_redraw(
            &owner,
            &mut resumed,
            &mut reopened,
            soul,
            fights.len(),
            fights.len(),
        )
        .await?;

        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

fn lever(boss: &str) -> TestResult<Position> {
    let key = if boss == GREEN { PURPLE } else { boss };
    let [x, y, z] = captured_boss_levers()
        .map_err(debug)?
        .into_iter()
        .find(|row| row.creature_key.as_deref() == Some(key))
        .and_then(|row| row.lever_positions.first().copied())
        .ok_or_else(|| format!("captured waiting pad for {key}"))?;
    Ok(Position {
        x: u16::try_from(x)?,
        y: u16::try_from(y)?,
        floor: -i8::try_from(z)?,
    })
}

async fn grant_access(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    soul: bool,
) -> TestResult {
    owner.admit_quest_session(admitted).await;
    let session = admitted.game_session_id;
    let player = admitted.runtime_actor.ok_or("access player")?;
    let (npc, lines): (&str, &[&str]) = if soul {
        ("oteryn:npc.flickering_soul", &["hi", "task", "yes"])
    } else {
        sqlx::query(
            "INSERT INTO game_type2_audit_activation VALUES(1,now()) ON CONFLICT (id) DO NOTHING",
        )
        .execute(&h.pool)
        .await?;
        (
            "oteryn:npc.bloodshade_sacrifice",
            &["hi", "quest", "detour", "yes", "yes"],
        )
    };
    let npc = rotten_blood_progression_fixtures::place_npc(owner, player, session, npc).await?;
    let _clock = owner.freeze_owner_clock_for_test();
    let clock = &owner.states.test_owner_time;
    boss_encounter_fixtures::maintain_ready(owner).await?;
    admitted_wire_fixtures::drive(owner, admitted, async |peer| {
        for (index, text) in lines.iter().enumerate() {
            clock.fetch_add(2_000_000, std::sync::atomic::Ordering::Relaxed);
            let request = npc_service::encode_npc_talk_intent(&npc_service::NpcTalkIntent {
                npc_actor: npc,
                text: (*text).into(),
            })
            .map_err(debug)?;
            let id = peer.next;
            let kind = npc_service::COMMAND_TYPE_NPC_TALK_INTENT;
            let result = peer.send(id, kind, &request).await?;
            assert_eq!(
                npc_service::decode_npc_intent_result(&result),
                Ok(npc_service::NpcIntentDisposition::Ok),
                "{text} at dialogue step {index}",
            );
            if !soul && index + 1 == lines.len() {
                assert_eq!(peer.send(id, kind, &request).await?, result);
                assert_eq!(peer.next, id + 1);
            }
        }
        Ok(())
    })
    .await?;
    let fence = soul_war_fixtures::current(owner, session).await?;
    if soul {
        assert!(
            h.root
                .read_soul_war_state(owner.character, owner.holder, fence)
                .await?
                .access()
        );
    } else {
        assert!(
            h.root
                .read_rotten_blood_state(owner.character, owner.holder, fence)
                .await?
                .access()
        );
        let fees: Vec<i64> = sqlx::query_scalar(
            "SELECT fee_gold_units FROM game_item_fee_burns WHERE cause_kind=15",
        )
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(
            fees,
            [i64::try_from(
                oteryn_gameplay_quests::quest::rotten_blood::ACCESS_PRICE
            )?]
        );
    }
    admitted.item_fence = Some(fence.item_fence());
    owner
        .activity_runtimes
        .remember(*admitted)
        .map_err(|_| "current access connection")?;
    Ok(())
}

async fn play_room(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    panel: &mut BossEncounterPanel,
    fight: &Fight,
    index: usize,
) -> TestResult {
    let player = admitted.runtime_actor.ok_or("World player")?;
    relocate(owner, player, admitted.game_session_id, lever(fight.boss)?).await?;
    panel.fields[0] = if fight.boss == GREEN {
        PURPLE
    } else {
        fight.boss
    }
    .into();
    let reply = activity_reply(owner, admitted, panel, Intent::Enter).await?;
    let wire::BossActivityReply::Accepted {
        deadline_unix_ms: Some(deadline),
        ..
    } = reply
    else {
        return Err(format!("{}: entry deadline absent: {reply:?}", fight.boss).into());
    };
    assert!(panel_text(panel).contains(&format!("Boss entry accepted. Deadline: {deadline}")));
    let fence = admitted.item_fence.ok_or("Instance fence")?;
    let RuntimeScopeRefV1::Instance { instance_id, .. } = fence.runtime_scope else {
        return Err("entry did not hand off to an Instance".into());
    };
    let instance = owner
        .activity_runtimes
        .get(fence.runtime_scope, fence.scope_ownership_generation.get())
        .ok_or("current Instance runtime")?;
    let view = owner.runtime_view(&instance);
    let session = admitted.game_session_id;
    let player = admitted.runtime_actor.ok_or("Instance player")?;
    view.refresh_quest_session(session, false).await;
    assert!(view.refresh_source_party_presence(player, session).await);
    drive_native_cycle(&view).await?;
    let clock = NativeOwnerClock::new(&view);
    if fight.room == Room::GoshnarsGreed {
        open_greed(&view, admitted, &clock).await?;
    } else if fight.room == Room::GoshnarsMegalomania {
        open_megalomania(&view, admitted, &clock).await?;
    }
    wait_for_creature(&view, &clock, fight.boss).await?;
    settle_fight(&view, admitted, fight, 32_300 + u64::try_from(index)?).await?;
    drop(clock);
    let experience: Vec<i64> = sqlx::query_scalar(
        "SELECT r.base_xp FROM game_party_kill_xp_receipts r
         JOIN game_party_kill_xp_members m USING (death_key)
         WHERE r.creature_key=$1 AND m.character_id=encode($2,'hex')::uuid",
    )
    .bind(fight.boss)
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        experience,
        [fight.experience],
        "{} real victory XP",
        fight.boss
    );

    let deadline: i64 = sqlx::query_scalar(
        "SELECT exit_deadline FROM game_boss_room_activities
         WHERE instance_id=encode($1,'hex')::uuid AND state=2",
    )
    .bind(instance_id.as_slice())
    .fetch_one(&h.pool)
    .await?;
    let clock = h.root.scoped_test_quest_clock((deadline + 999) / 1000)?;
    let result = activity_reply(owner, admitted, panel, Intent::Defeated).await?;
    drop(clock);
    assert!(matches!(
        result,
        wire::BossActivityReply::Accepted {
            deadline_unix_ms: None,
            ..
        }
    ));
    assert!(panel_text(panel).contains("Boss return accepted"));
    Ok(())
}

async fn check_redraw(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    panel: &mut BossEncounterPanel,
    soul: bool,
    wins: usize,
    total: usize,
) -> TestResult {
    let finished = wins == total;
    let count = if finished { 0 } else { u8::try_from(wins)? };
    let query = request(panel, Intent::Refresh).ok_or("live taint query")?;
    let id = admitted.continuity.next_command_id;
    let (status, payload) =
        boss_encounter_fixtures::exchange_kind(owner, admitted, id, query.kind, &query.payload)
            .await?;
    assert_eq!(status, CommandStatus::Accepted);
    assert!(apply_result(
        panel,
        &GatedCommandResult {
            command_id: id,
            server_sequence: admitted.continuity.server_sequence,
            status,
            payload,
        }
    ));
    let taint = panel
        .snapshot
        .as_ref()
        .and_then(|page| page.taints)
        .ok_or("live taints")?;
    let redraw = panel_text(panel);
    if soul {
        assert_eq!(taint.soul_war, count);
        assert!(redraw.contains(&format!("Soul War taints: {count}")));
    } else {
        let (flags, bosses) = [
            (0, "none"),
            (0b0010, "Murcion"),
            (0b0110, "Murcion Vemiath"),
            (0b1110, "Murcion Vemiath Chagorz"),
            (0b1111, "Ichgahal Murcion Vemiath Chagorz"),
        ][usize::from(count)];
        assert_eq!(
            (
                taint.rotten_blood,
                taint.rotten_blood_flags,
                taint.rotten_blood_final
            ),
            (count, flags, finished)
        );
        assert!(redraw.contains(&format!("Rotten Blood bosses defeated: {bosses}\n")));
        let final_status = if finished { "yes" } else { "no" };
        assert!(redraw.contains(&format!(
            "Rotten Blood taints: {count}; final taint: {final_status}"
        )));
    }
    Ok(())
}

async fn claim_chest(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult<std::num::NonZeroU32> {
    // Crystal 201189f8 data-global/scripts/quests/soul_war/action-reward_soul_war.lua:4-28.
    let session = admitted.game_session_id;
    let player = admitted.runtime_actor.ok_or("chest player")?;
    relocate(
        owner,
        player,
        session,
        Position {
            x: CHEST.x - 1,
            ..CHEST
        },
    )
    .await?;
    let fence = current(owner, session).await?;
    let reward = h
        .root
        .pending_soul_war_reward(owner.character, fence.character_id)
        .await?
        .ok_or("Megalomania earned a chest choice")?;
    let key = format!("oteryn:item.tibia.i{}", reward.item_source_id);
    let index = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|native| native.item_index())
        .ok_or("reward item index")?;
    let revision = index.revision(&key).ok_or("reward revision")?;
    let reference = index
        .definition_ref("Item", &key, revision)
        .ok_or("reward definition reference")?;
    let map = owner.bundle_map().ok_or("published chest map")?;
    let tile = compose_tile(
        &map.overlay,
        &map.facts,
        TilePos {
            x: CHEST.x,
            y: CHEST.y,
            floor: CHEST.floor,
        },
    )
    .map_err(debug)?
    .ok_or("published chest tile")?;
    let placement_key = tile
        .entries
        .iter()
        .find_map(|entry| match entry.source {
            EntrySource::Base {
                ordinal: 1,
                placement_key,
                ..
            } if entry.facts.appearance_id == 15487 => Some(placement_key),
            _ => None,
        })
        .ok_or("published chest placement")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&placement_key.to_be_bytes());
    let request = world_object::encode_use_intent(&world_object::WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(placement_key),
    })
    .map_err(debug)?;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("chest action pace")?;
    let id = admitted.continuity.next_command_id;
    let (status, payload) = boss_encounter_fixtures::exchange_kind(
        owner,
        admitted,
        id,
        world_object::COMMAND_TYPE_USE_INTENT,
        &request,
    )
    .await?;
    assert_eq!(status, CommandStatus::Accepted);
    assert_eq!(
        world_object::decode_use_result(&payload),
        Ok(world_object::UseDisposition::Committed)
    );
    Ok(reference)
}

async fn check_chest_snapshot(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    resumed: &mut AdmittedSession,
    reference: std::num::NonZeroU32,
) -> TestResult {
    let mut frames = Vec::new();
    boss_activity_fixtures::capture_current_snapshot(owner, resumed, &mut frames).await?;
    let mut body = Vec::new();
    let mut expected_chunk = 0;
    for frame in &frames {
        let envelope = decode_wire_envelope(frame).map_err(debug)?;
        if envelope.message_type() == MessageType::SnapshotChunk {
            assert_eq!(
                envelope.connection_generation(),
                resumed.continuity.connection_generation,
            );
            let (index, bytes) =
                decode_snapshot_chunk_framing(envelope.payload()).map_err(debug)?;
            assert_eq!(index, expected_chunk);
            expected_chunk += 1;
            body.extend_from_slice(bytes);
        }
    }
    let domains = decode_snapshot_body(&body).map_err(debug)?;
    let inventories: Vec<_> = domains
        .iter()
        .filter(|domain| domain.domain_id == item_view::STATE_DOMAIN_CHARACTER_INVENTORY)
        .collect();
    assert_eq!(inventories.len(), 1, "one inventory snapshot domain");
    let inventory =
        item_view::decode_character_inventory_with_equip_drop(inventories[0].payload, true)
            .map_err(debug)?;
    let mut panel = oteryn_client_ui::inventory::InventoryPanel::default();
    panel.apply(Some(inventory));
    let rewards: Vec<_> = panel
        .rows()
        .into_iter()
        .filter(|entry| entry.item_definition_ref == reference)
        .collect();
    assert_eq!(rewards.len(), 1, "one visible Soul War item");
    assert_eq!(rewards[0].count.get(), 1);
    assert!(panel.select(rewards[0].handle));
    assert!(panel.text().contains(&format!("{reference} ×1")));
    Ok(())
}

async fn check_owned_outfit(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    resumed: &mut AdmittedSession,
) -> TestResult {
    use cyclopedia_wire::gallery::{Kind, owned::Source};
    use oteryn_client_ui::cyclopedia_character::{
        CyclopediaCharacterPanel, Gallery, Intent, apply_result, request,
    };
    let mut panel = CyclopediaCharacterPanel {
        selected: true,
        ..Default::default()
    };
    panel.gallery.owned_selected = true;
    let query = request(&mut panel, Intent::GallerySource(Some(Source::Quest)))
        .ok_or("client quest outfit query")?;
    let id = resumed.continuity.next_command_id;
    let (status, payload) =
        boss_encounter_fixtures::exchange_kind(owner, resumed, id, query.kind, &query.payload)
            .await?;
    assert_eq!(status, CommandStatus::Accepted);
    assert!(apply_result(
        &mut panel,
        &GatedCommandResult {
            command_id: id,
            server_sequence: resumed.continuity.server_sequence,
            status,
            payload,
        },
    ));
    let page = panel.gallery.page.as_ref().ok_or("live gallery page")?;
    // content/cosmetics/outfits/authoring.json:15112-15122 maps the one grant
    // to the canonical outfit and its historical alias, with the same look.
    assert_eq!(page.total, 2);
    let rows = panel.gallery.rows();
    assert_eq!(
        rows.iter()
            .map(|row| (row.kind, row.key.as_str(), row.look_type))
            .collect::<Vec<_>>(),
        [
            (
                Kind::Outfit,
                "oteryn:content.outfit.decaying_defender_outfits",
                1662
            ),
            (Kind::Outfit, OUTFIT, 1662),
        ],
    );
    assert_eq!(Gallery::display_name(rows[1]), "Decaying Defender");
    for row in rows {
        assert_eq!(
            panel.gallery.ownership_label(row).as_deref(),
            Some("Owned · Quest")
        );
    }
    Ok(())
}

async fn find_creature(
    view: &ComposedFreshAdmission<'_, '_, '_>,
    key: &str,
) -> Option<ExactActorRef> {
    let runtime = view.runtime.lock().await;
    runtime
        .current_live_creature_census()
        .ok()?
        .into_iter()
        .find(|actor| runtime.matches_live_creature_identity(*actor, key.as_bytes()))
}

async fn wait_for_creature(
    view: &ComposedFreshAdmission<'_, '_, '_>,
    clock: &NativeOwnerClock<'_>,
    key: &str,
) -> TestResult<ExactActorRef> {
    drive_until(view, clock, async || {
        find_creature(view, key).await.is_some()
    })
    .await?;
    find_creature(view, key)
        .await
        .ok_or_else(|| format!("{key} missing after its native spawn").into())
}

async fn drive_until(
    view: &ComposedFreshAdmission<'_, '_, '_>,
    clock: &NativeOwnerClock<'_>,
    mut reached: impl AsyncFnMut() -> bool,
) -> TestResult {
    tokio::time::timeout(NATIVE_TURN_TIMEOUT, async {
        loop {
            let due = next_native_melee_deadline(view)
                .await?
                .max(view.owner_now().get());
            clock.set(due);
            if settle_monster_melee_at_until(view, due, &mut reached).await? {
                return Ok(());
            }
        }
    })
    .await?
}

async fn open_greed(
    view: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    clock: &NativeOwnerClock<'_>,
) -> TestResult {
    // https://tibia.fandom.com/wiki/Soul_War_Quest/Spoiler#Goshnar.27s_Greed
    for id in 32_201..=32_205 {
        if let Some(due) = view
            .states
            .spell_states
            .lock()
            .await
            .soul_war_callbacks
            .greed_spawn_due_for_test(greed::GREEDBEAST)
        {
            clock.set(view.owner_now().get().max(due));
        }
        defeat_phase_creature(view, admitted, clock, greed::GREEDBEAST, id).await?;
    }
    let at = greed::GreedMinion::Greedbeast.spawn_position();
    relocate(
        view,
        admitted.runtime_actor.ok_or("Greed player")?,
        admitted.game_session_id,
        Position {
            x: u16::try_from(at.x)?,
            y: u16::try_from(at.y)?,
            floor: -i8::try_from(at.floor)?,
        },
    )
    .await?;
    defeat_phase_creature(view, admitted, clock, greed::SOUL_SPHERE, 32_206).await?;
    drive_until(view, clock, async || {
        if let Some(boss) = find_creature(view, greed::GOSHNARS_GREED).await {
            return view
                .runtime
                .lock()
                .await
                .companion_snapshot(boss)
                .is_ok_and(|snapshot| {
                    !snapshot
                        .state
                        .policy
                        .damage_immunities
                        .iter()
                        .any(|kind| kind == "physical")
                });
        }
        false
    })
    .await
}

async fn open_megalomania(
    view: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    clock: &NativeOwnerClock<'_>,
) -> TestResult {
    // Stand off both beam axes of the pinned Purple spawn before the four
    // Aspect kills in https://tibia.fandom.com/wiki/Soul_War_Quest/Spoiler.
    relocate(
        view,
        admitted.runtime_actor.ok_or("Megalomania player")?,
        admitted.game_session_id,
        Position {
            x: 33706,
            y: 31640,
            floor: -14,
        },
    )
    .await?;
    for id in 32_210..=32_213 {
        defeat_phase_creature(view, admitted, clock, ASPECT, id).await?;
    }
    Ok(())
}

async fn defeat_phase_creature(
    view: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    clock: &NativeOwnerClock<'_>,
    key: &str,
    id: u64,
) -> TestResult {
    let actor = wait_for_creature(view, clock, key).await?;
    let player = admitted.runtime_actor.ok_or("phase player")?;
    let session = admitted.game_session_id;
    let now = view.owner_now();
    {
        let mut runtime = view.runtime.lock().await;
        let damage = runtime.companion_snapshot(actor).map_err(debug)?.health;
        let hit = runtime
            .borrow_exact_actor_commit_at_us(now.get())
            .commit_swing_damage_for_bound_attacker(
                actor,
                player,
                CommandRef::new(session, CommandId::new(id).map_err(debug)?),
                0,
                OwnerDamageCommand {
                    target: key.as_bytes(),
                    occurrence: &[],
                    binding: b"f-w11-campaign-phase",
                    damage,
                },
            )
            .map_err(debug)?;
        assert!(
            hit.applied && hit.health_after == 0,
            "{key} must die in the real phase"
        );
        if key == ASPECT {
            let lease = runtime
                .bound_attacker_lease(player, session)
                .map_err(debug)?;
            let states = view.states.spell_states.try_lock().map_err(debug)?;
            let attack = view.states.attack.try_lock().map_err(debug)?;
            record_creature_kill(
                &mut runtime,
                KillSink {
                    prey: Some(&states),
                    activity: &attack.shared_experience_cells(),
                    queue: attack.kills(),
                    rewards: view.reward_table(),
                    charms: Some(view.imported_charms),
                },
                actor,
                crate::combat::CapturedRewardPrincipal {
                    character: lease.character_id(),
                    lease_generation: lease.generation(),
                    session,
                    actor: player,
                },
                now.get() / 1000,
                Some(now),
            );
            assert!(attack.kills().has_session(session));
        } else {
            let mut death = runtime.borrow_combat_death();
            let receipt = death.committed_lethal_receipt(actor).map_err(debug)?;
            death.project_committed_lethal(receipt).map_err(debug)?;
        }
    }
    if key == ASPECT {
        tokio::time::timeout(NATIVE_TURN_TIMEOUT, async {
            loop {
                view.root.await_ready().await?;
                if view.drain_kill_rewards(session).await == DrainOutcome::Drained {
                    return Ok::<_, Box<dyn std::error::Error>>(());
                }
                tokio::task::yield_now().await;
            }
        })
        .await??;
    } else {
        drain_source_death(view, actor, now).await?;
    }
    Ok(())
}
