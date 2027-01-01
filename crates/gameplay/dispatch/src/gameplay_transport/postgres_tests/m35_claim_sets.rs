//! Crystal 201189f8 chest.lua:917-931: both independent Alawar claims, in either order.
use super::fixture::{Harness, debug, id, run};
use super::quest_callbacks_fixtures::{
    source_world_choices, source_world_objects, wire_use_targets_retained,
};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::item_ref_admission::{NativeItemWeights, generation_item_facts};
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

#[test]
fn m35_alawar_chests_grant_independently_before_the_journey_finishes() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| -> Result<(), String> {
            for reverse in [false, true] {
                scenario(reverse, Case::Alawar).map_err(|e| e.to_string())?;
            }
            Ok(())
        })?
        .join()
        .map_err(|_| "M35 dispatch scenario panicked")??;
    println!("M35_ALAWAR_POSTGRES_CASE_COMPLETED");
    Ok(())
}
#[test]
fn alawar_retained_lever_and_key_door_have_source_selectors() -> TestResult {
    use crate::map::door::DoorUse;
    use oteryn_world_bundle::bundle::placement_key;

    super::kill_reward_e2e_fixtures::scenario_thread::run("alawar-native-access", || {
        let deps = Dependencies::new()?;
        let (controller, _) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        let native = controller
            .active()
            .and_then(|generation| generation.native_gameplay())
            .ok_or("native gameplay")?;
        let world = super::qready1_reward_claims::retained_world((32105, 31567, -9), native)?;
        let door = placement_key(-9, 32107, 31568, 1).ok_or("vault door")?;
        let doors = world.facts().doors();
        assert_eq!(doors.use_key(door, 0, 4501), Some(DoorUse::Locked));
        assert!(matches!(
            doors.use_key(door, 0, 4502),
            Some(DoorUse::Toggled {
                revision: 1,
                open: true
            })
        ));
        let lever = placement_key(-8, 32180, 31633, 1).ok_or("vault lever")?;
        assert!(
            world
                .facts()
                .quest_callback_matches(lever, Some(30008), None, Some(2772))
        );
        Ok(())
    })
}

// Crystal 201189f8 chest.lua:2131-2161: these placements share ChestsWine storage.
#[test]
fn m35_dreamer_wine_alternatives_do_not_complete_other_required_groups() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| -> Result<(), String> {
            for reverse in [false, true] {
                scenario(reverse, Case::Wine).map_err(|e| e.to_string())?;
            }
            Ok(())
        })?
        .join()
        .map_err(|_| "M35 wine dispatch scenario panicked")??;
    println!("M35_WINE_ALTERNATIVES_POSTGRES_CASE_COMPLETED");
    Ok(())
}
fn definition(key: &str) -> TypedDefinitionRef {
    TypedDefinitionRef {
        family: "Item".into(),
        production_key: key.into(),
        revision_ref: "definition-r1".into(),
    }
}
#[derive(Clone, Copy)]
enum Case {
    Alawar,
    Wine,
    Fanfare,
    Key3520,
    Key3800,
    Koshei,
    BlackKnight { kill: bool },
    Behemoth,
    FireAxeBag,
    FireAxeAll,
    EmperorCookies,
    EdronGoblin,
    Draconia,
    GoblinTemple,
    CrystalWand,
    CircleRoom,
    DemonaRing,
    DoubleHero,
    Katana,
    Longsword,
    GriffinShield,
    SkullOfRatha,
}

// Crystal 201189f chest.lua: UID5018 is access; UID6142 is the final Fanfare.
#[test]
fn m35_fanfare_access_key_does_not_complete_but_final_chest_does() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| -> Result<(), String> {
            for case in [Case::Key3520, Case::Fanfare] {
                scenario(false, case).map_err(|e| e.to_string())?;
            }
            Ok(())
        })?
        .join()
        .map_err(|_| "M35 Fanfare dispatch scenario panicked")??;
    println!("M35_FANFARE_POSTGRES_CASE_COMPLETED");
    Ok(())
}
// Crystal 201189f8 chest.lua: UID6165..6167 are independent corpse rewards.
#[test]
fn m35_griffin_shield_dispatch_requires_all_three_rewards_in_either_order() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| -> Result<(), String> {
            for reverse in [false, true] {
                scenario(reverse, Case::GriffinShield).map_err(|e| e.to_string())?;
            }
            Ok(())
        })?
        .join()
        .map_err(|_| "M35 Griffin Shield scenario panicked")??;
    println!("M35_GRIFFIN_SHIELD_POSTGRES_CASE_COMPLETED");
    Ok(())
}
// Crystal 201189f8 chest.lua: UID6146..6148 are three independent rewards.
#[test]
fn m35_longsword_dispatch_requires_all_three_rewards_in_either_order() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| -> Result<(), String> {
            for reverse in [false, true] {
                scenario(reverse, Case::Longsword).map_err(|e| e.to_string())?;
            }
            Ok(())
        })?
        .join()
        .map_err(|_| "M35 Longsword scenario panicked")??;
    println!("M35_LONGSWORD_POSTGRES_CASE_COMPLETED");
    Ok(())
}
// Crystal 201189f8 chest.lua:1850-1864: independent Katana corpse rewards.
#[test]
fn m35_katana_dispatch_requires_both_rewards_in_either_order() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| -> Result<(), String> {
            for reverse in [false, true] {
                scenario(reverse, Case::Katana).map_err(|e| e.to_string())?;
            }
            Ok(())
        })?
        .join()
        .map_err(|_| "M35 Katana scenario panicked")??;
    println!("M35_KATANA_POSTGRES_CASE_COMPLETED");
    Ok(())
}
// Crystal 201189f8 chest.lua: Demona Ring's two independent rewards.
#[test]
fn m35_source_pair_demona_ring_requires_both_rewards_in_either_order() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| -> Result<(), String> {
            for reverse in [false, true] {
                scenario(reverse, Case::DemonaRing).map_err(|e| e.to_string())?;
            }
            Ok(())
        })?
        .join()
        .map_err(|_| "M35 Demona Ring scenario panicked")??;
    println!("M35_DEMONA_RING_POSTGRES_CASE_COMPLETED");
    Ok(())
}
// Crystal 201189f8 chest.lua: Double Hero's two independent rewards.
#[test]
fn m35_source_pair_double_hero_requires_both_rewards_in_either_order() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| -> Result<(), String> {
            for reverse in [false, true] {
                scenario(reverse, Case::DoubleHero).map_err(|e| e.to_string())?;
            }
            Ok(())
        })?
        .join()
        .map_err(|_| "M35 Double Hero scenario panicked")??;
    println!("M35_DOUBLE_HERO_POSTGRES_CASE_COMPLETED");
    Ok(())
}
// Crystal 201189f8 chest.lua: Circle Room's two independent rewards.
#[test]
fn m35_circle_room_dispatch_requires_both_rewards_in_either_order() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| -> Result<(), String> {
            for reverse in [false, true] {
                scenario(reverse, Case::CircleRoom).map_err(|e| e.to_string())?;
            }
            Ok(())
        })?
        .join()
        .map_err(|_| "M35 Circle Room scenario panicked")??;
    println!("M35_CIRCLE_ROOM_POSTGRES_CASE_COMPLETED");
    Ok(())
}
// Crystal 201189f8 chest.lua:1540-1554: independent Crystal Wand rewards.
#[test]
fn m35_crystal_wand_dispatch_requires_both_rewards_in_either_order() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| -> Result<(), String> {
            for reverse in [false, true] {
                scenario(reverse, Case::CrystalWand).map_err(|e| e.to_string())?;
            }
            Ok(())
        })?
        .join()
        .map_err(|_| "M35 Crystal Wand scenario panicked")??;
    println!("M35_CRYSTAL_WAND_POSTGRES_CASE_COMPLETED");
    Ok(())
}
#[test]
fn m35_goblin_temple_dispatch_requires_both_complete_bags_in_either_order() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| -> Result<(), String> {
            for reverse in [false, true] {
                scenario(reverse, Case::GoblinTemple).map_err(|e| e.to_string())?;
            }
            Ok(())
        })?
        .join()
        .map_err(|_| "M35 Goblin Temple scenario panicked")??;
    println!("M35_GOBLIN_TEMPLE_POSTGRES_CASE_COMPLETED");
    Ok(())
}
#[test]
fn m35_draconia_dispatch_requires_both_complete_bags_in_either_order() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| -> Result<(), String> {
            for reverse in [false, true] {
                scenario(reverse, Case::Draconia).map_err(|e| e.to_string())?;
            }
            Ok(())
        })?
        .join()
        .map_err(|_| "M35 Draconia scenario panicked")??;
    println!("M35_DRACONIA_POSTGRES_CASE_COMPLETED");
    Ok(())
}
#[test]
fn m35_edron_goblin_native_chests_grant_both_rewards_and_complete() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("edron-goblin-native-chests", || {
        scenario(false, Case::EdronGoblin)
    })
}

#[test]
fn m35_emperor_cookies_native_key_3800_does_not_complete_quest() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("emperor-cookies-native-key", || {
        scenario(false, Case::Key3800)
    })
}

#[test]
fn m35_emperor_cookies_and_key3802_complete_only_after_both_in_either_order() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| -> Result<(), String> {
            for reverse in [false, true] {
                scenario(reverse, Case::EmperorCookies).map_err(|e| e.to_string())?;
            }
            Ok(())
        })?
        .join()
        .map_err(|_| "M35 Emperor Cookies scenario panicked")??;
    println!("M35_EMPEROR_COOKIES_POSTGRES_CASE_COMPLETED");
    Ok(())
}
#[test]
fn m35_fire_axe_two_floor_rewards_complete_only_after_both_in_either_order() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| -> Result<(), String> {
            for reverse in [false, true] {
                scenario(reverse, Case::FireAxeAll).map_err(|e| e.to_string())?;
            }
            Ok(())
        })?
        .join()
        .map_err(|_| "M35 two-floor Fire Axe scenario panicked")??;
    println!("M35_FIRE_AXE_TWO_FLOOR_POSTGRES_CASE_COMPLETED");
    Ok(())
}
// Crystal 201189f8 chest.lua:1078-1087: complete bag, not a 200-item necklace stack.
// Tibia Global (Fire Axe Quest/Spoiler rev 855030): the axe is only in the Pile of Bones.
#[test]
fn m35_fire_axe_bag_grants_all_children_without_finishing_on_first_chest() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario(false, Case::FireAxeBag).map_err(|e| e.to_string()))?
        .join()
        .map_err(|_| "M35 Fire Axe dispatch scenario panicked")??;
    println!("M35_FIRE_AXE_BAG_POSTGRES_CASE_COMPLETED");
    Ok(())
}
#[test]
fn m35_behemoth_dispatch_completes_after_four_native_chests() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario(false, Case::Behemoth).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "Behemoth claim-set scenario panicked")??;
    Ok(())
}

// Crystal 201189f8 chest.lua:932-947: independent Crown Armor and Crown Shield.
#[test]
fn m35_black_knight_dispatch_requires_both_rewards_in_either_order() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| -> Result<(), String> {
            for reverse in [false, true] {
                scenario(reverse, Case::BlackKnight { kill: true }).map_err(|e| e.to_string())?;
            }
            scenario(false, Case::BlackKnight { kill: false }).map_err(|e| e.to_string())?;
            Ok(())
        })?
        .join()
        .map_err(|_| "M35 Black Knight dispatch scenario panicked")??;
    println!("M35_BLACK_KNIGHT_POSTGRES_CASE_COMPLETED");
    Ok(())
}
// Crystal 201189f8 chest.lua:2459-2472: the two final reward storage groups.
#[test]
fn m35_koshei_dispatch_requires_legs_and_platinum_in_either_order() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| -> Result<(), String> {
            for reverse in [false, true] {
                scenario(reverse, Case::Koshei).map_err(|e| e.to_string())?;
            }
            Ok(())
        })?
        .join()
        .map_err(|_| "M35 Koshei dispatch scenario panicked")??;
    println!("M35_KOSHEI_POSTGRES_CASE_COMPLETED");
    Ok(())
}
pub(super) fn skull_of_ratha() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("qc-skull-of-ratha-aggregate", || {
        scenario(false, Case::SkullOfRatha)
    })
}

fn scenario(reverse: bool, case: Case) -> TestResult {
    let skull = matches!(case, Case::SkullOfRatha);
    let wine = matches!(case, Case::Wine);
    let access_key = matches!(case, Case::Key3520 | Case::Key3800);
    let (chest, appearance, quest, choices): (_, _, _, &[(u16, u16)]) = match case {
        Case::SkullOfRatha => (
            (32845, 31917, -6),
            2472,
            "oteryn:quest.skull_of_ratha_quest",
            &[(32845, 6083), (32847, 6084), (32867, 6188)],
        ),
        Case::Wine => (
            (32749, 32341, -14),
            2469,
            "oteryn:quest.dreamer_s_challenge_quest",
            &[(32749, 6197), (32751, 6198), (32753, 6199), (32755, 6200)],
        ),
        Case::Alawar => (
            (32105, 31567, -9),
            2472,
            "oteryn:quest.alawar_s_vault_quest",
            &[(32105, 6045), (32109, 6046)],
        ),
        Case::Fanfare => (
            (32390, 31769, -9),
            2472,
            "oteryn:quest.fanfare_quest",
            &[(32390, 6142)],
        ),
        Case::GriffinShield => (
            (32498, 31721, -15),
            4240,
            "oteryn:quest.griffin_shield_quest",
            &[(32498, 6165), (32500, 6166), (32503, 6167)],
        ),
        Case::Longsword => (
            (32649, 31969, -9),
            2472,
            "oteryn:quest.longsword_quest",
            &[(32649, 6146), (32650, 6147), (32651, 6148)],
        ),
        Case::Katana => (
            (32175, 32145, -11),
            4240,
            "oteryn:quest.katana_quest",
            &[(32175, 6162), (32174, 6163)],
        ),
        Case::DemonaRing => (
            (32504, 31596, -14),
            2472,
            "oteryn:quest.demona_ring_quest",
            &[(32504, 6126), (32515, 6127)],
        ),
        Case::DoubleHero => (
            (33109, 31679, -13),
            2469,
            "oteryn:quest.double_hero_quest",
            &[(33109, 6032), (33110, 6033)],
        ),
        Case::CircleRoom => (
            (32495, 31992, -14),
            2469,
            "oteryn:quest.circle_room_quest",
            &[(32495, 6122), (32497, 6123)],
        ),
        Case::CrystalWand => (
            (32479, 31611, -15),
            2472,
            "oteryn:quest.crystal_wand_quest",
            &[(32479, 6124), (32481, 6125)],
        ),
        Case::GoblinTemple => (
            (31973, 32209, -12),
            2472,
            "oteryn:quest.goblin_temple_quest",
            &[(31973, 6118), (31977, 6119)],
        ),
        Case::Draconia => (
            (32803, 31582, -2),
            2472,
            "oteryn:quest.draconia_quest",
            &[(32803, 6023), (32804, 6024)],
        ),
        Case::EdronGoblin => (
            (33095, 31800, -10),
            2469,
            "oteryn:quest.edron_goblin_quest",
            &[(33095, 6034), (33095, 6035)],
        ),
        Case::EmperorCookies => (
            (32648, 31905, -3),
            2472,
            "oteryn:quest.emperor_s_cookies_quest",
            &[(32648, 5004), (32599, 5005)],
        ),
        Case::FireAxeAll => (
            (33078, 31656, -11),
            2472,
            "oteryn:quest.fire_axe_quest",
            &[(33078, 6067), (33084, 6036)],
        ),
        Case::FireAxeBag => (
            (33078, 31656, -11),
            2472,
            "oteryn:quest.fire_axe_quest",
            &[(33078, 6067)],
        ),
        Case::Behemoth => (
            (33294, 31658, -13),
            2472,
            "oteryn:quest.behemoth_quest",
            &[(33294, 6075), (33295, 6052), (33297, 6053), (33298, 6054)],
        ),
        Case::BlackKnight { .. } => (
            (32868, 31955, -11),
            3634,
            "oteryn:quest.black_knight_quest",
            &[(32868, 6047), (32880, 6048)],
        ),
        Case::Koshei => (
            (33261, 32444, -12),
            2472,
            "oteryn:quest.koshei_the_deathless_quest",
            &[(33261, 6240), (33261, 6241)],
        ),
        Case::Key3800 => (
            (32605, 31908, -3),
            2472,
            "oteryn:quest.emperor_s_cookies_quest",
            &[(32605, 5003)],
        ),
        Case::Key3520 => (
            (32376, 31802, -7),
            2473,
            "oteryn:quest.fanfare_quest",
            &[(32376, 5018)],
        ),
    };
    if matches!(case, Case::Behemoth | Case::BlackKnight { .. }) {
        for &(x, unique) in choices {
            let attrs = super::classic_quest_source_fixtures::committed_attrs(
                (x, chest.1, chest.2),
                appearance,
            )?;
            assert_eq!(attrs.unique, Some(unique));
        }
    }
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "m35_claim_sets", true, false).await?;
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
        let native = generation.native_gameplay().ok_or("native")?;
        if wine {
            for (key, weight) in [
                ("oteryn:item.tibia.i6498", 150),
                ("oteryn:item.tibia.i3602", 400),
                ("oteryn:item.tibia.i2874", 180),
            ] {
                let facts = generation_item_facts(native, &definition(key)).map_err(debug)?;
                assert_eq!(facts.weight, Some(weight));
                assert_ne!(
                    facts.stack,
                    crate::durability::item_transfer::ItemStackClass::Unknown
                );
            }
        }
        let fire_axe = matches!(case, Case::FireAxeAll | Case::FireAxeBag);
        let black_knight = matches!(case, Case::BlackKnight { .. });
        let knight_entry = if black_knight {
            Some(
                super::quest_world_callbacks_fixtures::callback("black-knight-chamber")?
                    .selector
                    .position
                    .ok_or("Black Knight chamber entrance")?,
            )
        } else {
            None
        };
        let native_claims: &[&str] = match case {
            Case::EmperorCookies => &[
                "oteryn:reward-claim.quest.u6_1.emperors_cookies.rewards.cookies",
                "oteryn:reward-claim.quest.key.id3802",
            ],
            Case::BlackKnight { .. } => &[
                "oteryn:reward-claim.kv.blackknight1",
                "oteryn:reward-claim.kv.blackknight2",
            ],
            Case::EdronGoblin => &[
                "oteryn:reward-claim.kv.edrongoblin1",
                "oteryn:reward-claim.kv.edrongoblin2",
            ],
            Case::Fanfare => &["oteryn:reward-claim.kv.fanfare"],
            Case::Key3520 => &["oteryn:reward-claim.quest.key.id3520"],
            Case::Key3800 => &["oteryn:reward-claim.quest.key.id3800"],
            _ => &[],
        };
        let alawar = matches!(case, Case::Alawar);
        let world = if let Some(entry) = knight_entry {
            use super::l6_world_pickups_fixtures::{NativeCrop, native_scene};
            let region = ((-entry.floor).try_into()?, entry.x / 256, entry.y / 256);
            let start = (entry.x - 1, entry.y);
            let crop = |bounds| NativeCrop {
                bytes: include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../../content/world/placements/region-z11-x128-y124.b3"
                )),
                region,
                bounds,
                start,
                expected: Vec::new(),
            };
            // Keep the chamber entry, spawn and each chest approach. Travel
            // between crops is staged below so the exit portal is out of scope.
            native_scene(
                native,
                vec![
                    crop((entry.x - 2, entry.y - 3, entry.x + 3, entry.y + 2)),
                    crop((choices[0].0 - 1, chest.1 - 1, choices[0].0 + 2, chest.1 + 1)),
                    crop((choices[1].0 - 1, chest.1 - 1, choices[1].0 + 2, chest.1 + 1)),
                ],
                &[],
            )?
        } else if fire_axe || alawar || !native_claims.is_empty() {
            super::qready1_reward_claims::retained_world(chest, native)?
        } else if skull {
            super::qc_pinned_world::world(native)?
        } else if matches!(case, Case::GriffinShield) {
            source_world_objects(
                chest,
                &[
                    (32498, 31721, 6165, 4240),
                    (32500, 31721, 6166, 4024),
                    (32503, 31724, 6167, 4024),
                ],
            )?
        } else if matches!(case, Case::Katana) {
            source_world_objects(
                chest,
                &[(32175, 32145, 6162, 4240), (32174, 32149, 6163, 4240)],
            )?
        } else if matches!(case, Case::Koshei) {
            source_world_objects(
                chest,
                &[(33261, 32444, 6240, 2472), (33261, 32448, 6241, 2480)],
            )?
        } else {
            source_world_choices(chest, choices, appearance)?
        };
        let mut bound = crate::content::world_reward_claims::bind_embedded_reward_claims(
            world.base().as_ref(),
            &|_| true,
        )?;
        if alawar {
            let is_vault_claim = |key: &str| {
                matches!(
                    key,
                    "oteryn:reward-claim.kv.alawars_vault1"
                        | "oteryn:reward-claim.kv.alawars_vault2"
                )
            };
            bound
                .served
                .retain(|claim| is_vault_claim(claim.key.as_str()));
            bound.unbound.retain(|p| is_vault_claim(&p.claim));
            bound.left_out.retain(|(key, _)| is_vault_claim(key));
        }
        if fire_axe {
            let is_fire_axe_claim = |key: &str| {
                key == "oteryn:reward-claim.kv.fireaxe1"
                    || (matches!(case, Case::FireAxeAll)
                        && key == "oteryn:reward-claim.kv.fireaxe2")
            };
            bound
                .served
                .retain(|claim| is_fire_axe_claim(claim.key.as_str()));
            bound.unbound.retain(|p| is_fire_axe_claim(&p.claim));
            bound.left_out.retain(|(key, _)| is_fire_axe_claim(key));
        }
        if skull {
            bound.served.retain(|claim| {
                claim.placements.iter().any(|placement| {
                    let Some((_, ordinal)) =
                        crate::map::view::placement_of(placement.bundle_placement_key)
                    else {
                        return false;
                    };
                    world
                        .base()
                        .tile(placement.cell.x, placement.cell.y, placement.cell.floor)
                        .and_then(|tile| tile.unique(ordinal))
                        .is_some_and(|object| choices.iter().any(|&(_, uid)| object.unique == uid))
                })
            });
        }
        if !native_claims.is_empty() {
            bound
                .served
                .retain(|claim| native_claims.contains(&claim.key.as_str()));
        }
        for claim in &bound.served {
            let mint_transition =
                oteryn_gameplay_quests::quest::completion_sets::mint_transition_for_claim(
                    claim.key.as_str(),
                )?;
            if mint_transition.is_some() {
                assert!(
                    claim
                        .placements
                        .iter()
                        .all(|p| p.placement.quest_transition.is_none()),
                    "mint-only claims must retain their receipt-bound completion owner"
                );
            }
            assert!(
                claim.placements.iter().all(|p| {
                    p.placement
                        .quest_transition
                        .as_deref()
                        .or(mint_transition)
                        .is_some()
                        != access_key
                }),
                "source chest must bind a claim-set transition"
            );
        }
        assert_eq!(
            bound.served.len(),
            if matches!(case, Case::Behemoth) {
                4
            } else if matches!(
                case,
                Case::Longsword | Case::GriffinShield | Case::SkullOfRatha
            ) {
                3
            } else if matches!(
                case,
                Case::Alawar
                    | Case::Koshei
                    | Case::BlackKnight { .. }
                    | Case::FireAxeAll
                    | Case::EmperorCookies
                    | Case::EdronGoblin
                    | Case::Draconia
                    | Case::GoblinTemple
                    | Case::CrystalWand
                    | Case::CircleRoom
                    | Case::DemonaRing
                    | Case::DoubleHero
                    | Case::Katana
            ) {
                2
            } else {
                1
            },
            "left out: {:?}; unbound: {:?}",
            bound.left_out,
            bound.unbound
        );
        let catalogue = Some(std::sync::Arc::new(
            oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                .map_err(debug)?
                .catalogue()
                .clone(),
        ));
        let cells = world
            .movement_cells(activated.qualified_room().movement_cells())
            .map_err(debug)?;
        let adjacent = |x, y, floor| -> TestResult<MovementLocalPosition> {
            use crate::map::overlay::TilePos;
            let cell = [
                (x - 1, y),
                (x + 1, y),
                (x, y - 1),
                (x, y + 1),
                (x - 1, y - 1),
                (x + 1, y - 1),
                (x - 1, y + 1),
                (x + 1, y + 1),
            ]
            .into_iter()
            .map(|(x, y)| TilePos { x, y, floor })
            .find(|cell| world.enterable(*cell))
            .ok_or("native chest has no neighboring tile")?;
            Ok(MovementLocalPosition {
                x: i32::from(cell.x),
                y: i32::from(cell.y),
                floor: -i16::from(cell.floor),
            })
        };
        let at = if let Some(entry) = knight_entry {
            let approach = oteryn_gameplay_quests::quest::world_callbacks::Position {
                x: entry.x - 1,
                ..entry
            };
            super::quest_world_callbacks_fixtures::local(approach)
        } else if native_claims.is_empty() {
            MovementLocalPosition {
                x: if alawar {
                    32106
                } else {
                    i32::from(chest.0) - 1
                },
                y: i32::from(chest.1),
                floor: -i16::from(chest.2),
            }
        } else {
            adjacent(chest.0, chest.1, chest.2)?
        };
        let frame_binding = if skull {
            world.frame_binding_digest(deps.admitted.world_id)
        } else {
            activated.frame_binding().digest()
        };
        deps.combat_room = Some(
            activated
                .qualified_room()
                .bundle_view(
                    cells.clone(),
                    frame_binding,
                    world.map_revision_digest(),
                    crate::content::NativeEntryStart {
                        x: at.x,
                        y: at.y,
                        floor: at.floor,
                    },
                )
                .ok_or("qualified claim-set Bundle room")?,
        );
        let pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            frame_binding,
            world.map_revision_digest(),
            (at.x, at.y, at.floor),
        );
        let world_id = deps.admitted.world_id;
        let channel_id = deps.admitted.channel_id;
        let game_session_id = deps.admitted.game_session_id;
        let runtime_at = |position| -> TestResult<_> {
            let mut runtime = ChannelRuntimeV1::from_committed_assignment(
                world_id,
                channel_id,
                crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
                1,
                1,
                1,
                "runtime-scope-assignment:1",
                2,
                pin.clone(),
            )
            .map_err(debug)?;
            let reservation = runtime
                .reserve_fresh_session(game_session_id)
                .map_err(debug)?;
            let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
            runtime
                .initialize_pinned_test_position(actor, position)
                .map_err(debug)?;
            Ok((runtime, actor))
        };
        let (runtime, actor) = runtime_at(at)?;
        deps.actor = actor;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(deps.admitted.game_session_id)
                .await?
                .0;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
        if matches!(case, Case::Draconia | Case::BlackKnight { .. }) {
            let binding = catalogue
                .as_ref()
                .and_then(|catalogue| catalogue.authored_bindings())
                .and_then(|bindings| {
                    bindings
                        .quests
                        .iter()
                        .find(|binding| binding.quest == quest)
                })
                .ok_or("canonical claim-set binding")?;
            let minimum = if matches!(case, Case::Draconia) {
                use crate::map::door::DoorUse;
                use oteryn_world_bundle::bundle::placement_key;

                assert!(binding.admission.is_none());
                let tower =
                    super::qready1_reward_claims::retained_world((32804, 31583, -2), native)?;
                let door = placement_key(-2, 32804, 31583, 1).ok_or("Draconia tower door")?;
                let doors = tower.facts().doors();
                assert_eq!(
                    doors.toggle(door, 0, false, 24, true),
                    Some(DoorUse::Locked)
                );
                assert_eq!(
                    doors.toggle(door, 0, false, 25, true),
                    Some(DoorUse::Toggled {
                        revision: 1,
                        open: true
                    })
                );
                25
            } else {
                let minimum = binding
                    .admission
                    .as_ref()
                    .ok_or("canonical claim-set level admission")?
                    .minimum_level;
                assert_eq!(minimum, 50);
                minimum
            };
            let progression = h
                .root
                .read_character_progression(&authority, fence.character_id)
                .await
                .map_err(debug)?
                .ok_or("claim-set fixture progression")?;
            assert_eq!(progression.level, 50);
            assert!(progression.level >= minimum);
        }
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice())
            .bind(frame_binding.as_slice()).execute(&h.pool).await?;
        let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
        h.root
            .initialize_admission_equipment(
                &authority,
                &h.node,
                &fence,
                generation.identity().server_artifact_digest(),
                fresh.operation(),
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
                    definition: definition("oteryn:item.tibia.i2854"),
                    ..crate::durability::starter_grant::StarterTemplate::main()
                },
            )
            .await
            .map_err(debug)?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);

        // Every listed quest's authored admission or chest requires live Premium.
        let premium = if fire_axe || matches!(case, Case::DoubleHero | Case::Koshei | Case::Wine) {
            use crate::gameplay_transport::spell_premium_coordinator::{
                SpellPremiumCoordinator, purchase_fixture,
            };
            let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
            h.root
                .latch_premium_activation(
                    &activation.activation_id,
                    activation.switch_over_us,
                    activation.switch_over_us + 60_000_000,
                )
                .await
                .map_err(debug)?;
            Some(SpellPremiumCoordinator::new(
                consumer,
                Some(clock),
                Some(activation),
                Some(h.root.clone()),
            ))
        } else {
            None
        };
        let channel_states = std::sync::Arc::new(
            crate::gameplay_transport::channel_states::ChannelSessionStates::default(),
        );
        let clock_origin = std::time::Instant::now();
        let mut position = at;
        let mut command = 1;
        let mut setup_quest_receipts = 0;
        if let (Some(entry), Case::BlackKnight { kill }) = (knight_entry, case) {
            use super::quest_world_callbacks_fixtures::local;
            use super::questpc7_native_deaths_fixtures::{lethal_creature, prepare_native_hunter};
            let objective = oteryn_gameplay_quests::quest::death_objectives::load()?
                .iter()
                .find(|rule| rule.quest == quest)
                .ok_or("Black Knight death objective")?;
            let mut owner = deps.owner(&h, &authority);
            owner.states = std::sync::Arc::clone(&channel_states);
            owner.clock_origin = clock_origin;
            owner.active_generation = Some(generation);
            owner.movement_cells = (&cells).into();
            owner.quest_catalogue = catalogue.clone();
            admitted.runtime_actor = Some(deps.actor);
            super::qengine_outfit_stories_fixtures::seed_production_progression_context(
                &h,
                &owner,
                admitted.game_session_id,
            )
            .await?;
            owner.admit_progression_session(&mut admitted).await;
            owner.admit_quest_session(&admitted).await;
            deps.initialize(&owner).await;
            prepare_native_hunter(&owner, &admitted).await?;
            super::questpc6_fibula_route_fixtures::level(&owner, &mut admitted, 50).await?;
            walk(
                &owner,
                &mut admitted,
                &mut command,
                &mut position,
                local(entry),
                0,
            )
            .await?;
            assert_eq!(
                super::m39_bone_journey_fixtures::stage(&h, &objective.stage).await?,
                Some(objective.stage_value)
            );
            if kill {
                let knight = {
                    let mut runtime = owner.runtime.lock().await;
                    let policy = runtime
                        .companion_policy(&objective.creature)
                        .map_err(debug)?;
                    let spawn = MovementLocalPosition {
                        y: position.y - 2,
                        ..position
                    };
                    let knight = runtime
                        .admit_encounter_actor(&objective.creature, policy.maximum_health, spawn)
                        .map_err(debug)?;
                    runtime
                        .install_creature_policy(knight, &objective.creature)
                        .map_err(debug)?;
                    knight
                };
                lethal_creature(&owner, &admitted, knight, 5001, &objective.creature).await?;
            }
            assert_eq!(
                super::m39_bone_journey_fixtures::stage(&h, &objective.counter)
                    .await?
                    .unwrap_or(0),
                if kill { i64::from(objective.required) } else { 0 }
            );
            setup_quest_receipts =
                sqlx::query_scalar("SELECT count(*) FROM game_character_quest_receipts")
                    .fetch_one(&h.pool)
                    .await?;
        }
        if fire_axe {
            // The authored admission asks for level 60, and completion for the guardian kill
            // and the pick passage; the full journey earns both, here they are before-state.
            let mut owner = deps.owner(&h, &authority);
            owner.states = std::sync::Arc::clone(&channel_states);
            owner.clock_origin = clock_origin;
            owner.active_generation = Some(generation);
            owner.movement_cells = (&cells).into();
            owner.quest_catalogue = catalogue.clone();
            admitted.runtime_actor = Some(deps.actor);
            super::qengine_outfit_stories_fixtures::seed_production_progression_context(
                &h,
                &owner,
                admitted.game_session_id,
            )
            .await?;
            owner.admit_progression_session(&mut admitted).await;
            owner.admit_quest_session(&admitted).await;
            deps.initialize(&owner).await;
            super::questpc6_fibula_route_fixtures::level(&owner, &mut admitted, 60).await?;
            super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
                &h,
                &owner,
                &admitted,
                &["s2", "s3"].map(|stage| {
                    let quest = "oteryn:quest-progress/chosen-source/fire_axe_quest";
                    (format!("{quest}/{stage}"), 1)
                }),
                61,
            )
            .await?;
        }
        for index in 0..choices.len() {
            let position_index = if reverse {
                choices.len() - index - 1
            } else {
                index
            };
            let x = choices[position_index].0;
            let basement = skull && position_index == 2;
            let y = if basement {
                31909
            } else if matches!(case, Case::EmperorCookies) {
                if position_index == 0 { 31905 } else { 31923 }
            } else if matches!(case, Case::EdronGoblin) {
                chest.1 + u16::try_from(position_index)?
            } else if matches!(case, Case::FireAxeAll) {
                if position_index == 0 { 31656 } else { 31650 }
            } else if matches!(case, Case::GriffinShield) && position_index == 2 {
                31724
            } else if matches!(case, Case::Koshei | Case::Katana) {
                chest.1 + 4 * u16::try_from(position_index)?
            } else {
                chest.1
            };
            let floor = if basement {
                -8
            } else if matches!(case, Case::EmperorCookies) && position_index == 1 {
                -6
            } else if matches!(case, Case::FireAxeAll) && position_index == 1 {
                -12
            } else {
                chest.2
            };
            let destination = if native_claims.is_empty() {
                MovementLocalPosition {
                    x: if alawar && position_index == 0 {
                        i32::from(x) + 1
                    } else {
                        i32::from(x) - 1
                    },
                    y: i32::from(y),
                    floor: -i16::from(floor),
                }
            } else {
                adjacent(x, y, floor)?
            };
            if skull
                || black_knight
                || matches!(
                    case,
                    Case::FireAxeAll | Case::EmperorCookies | Case::EdronGoblin
                )
            {
                // Fixture admission at each literal source endpoint; travel is not
                // under test. Keep the same SQL session fence and command stream.
                let (runtime, actor) = runtime_at(destination)?;
                deps.actor = actor;
                deps.runtime = tokio::sync::Mutex::new(runtime);
                admitted.runtime_actor = Some(actor);
                position = destination;
            }
            // Rebuild the caller while retaining the Channel's command-stream truth.
            // Drop its quest cache so admission must reload the durable claim tracks.
            let mut owner = deps.owner(&h, &authority);
            owner.states = std::sync::Arc::clone(&channel_states);
            owner.clock_origin = clock_origin;
            owner
                .states
                .quest_sessions
                .lock()
                .map_err(|_| "quest cache")?
                .remove(&admitted.game_session_id);
            owner.active_generation = Some(generation);
            owner.movement_cells = (&cells).into();
            owner.quest_catalogue = catalogue.clone();
            owner.premium_coordinator = premium.as_ref();
            if premium.is_some() {
                owner.admit_premium(id(40), admitted.game_session_id);
            }
            owner.admit_progression_session(&mut admitted).await;
            owner.admit_quest_session(&admitted).await;
            deps.initialize(&owner).await;
            deps.bind_lease(fence).await?;
            walk(
                &owner,
                &mut admitted,
                &mut command,
                &mut position,
                // Beside the chest: its own tile and those of its neighbours send a player back.
                MovementLocalPosition {
                    x: i32::from(x),
                    y: i32::from(y),
                    floor: -i16::from(floor),
                },
                1,
            )
            .await?;
            let key = if fire_axe || alawar || skull {
                let key = bound
                    .served
                    .iter()
                    .flat_map(|claim| &claim.placements)
                    .find(|p| (p.cell.x, p.cell.y, p.cell.floor) == (x, y, floor))
                    .ok_or("shipped claim-set placement")?
                    .bundle_placement_key;
                let (_, ordinal) =
                    crate::map::view::placement_of(key).ok_or("placement ordinal")?;
                let unique = world
                    .base()
                    .tile(x, y, floor)
                    .and_then(|tile| tile.unique(ordinal))
                    .ok_or("shipped claim-set UID")?;
                assert_eq!(unique.unique, choices[position_index].1);
                key
            } else if !native_claims.is_empty() {
                bound
                    .served
                    .iter()
                    .flat_map(|claim| &claim.placements)
                    .find(|p| (p.cell.x, p.cell.y, p.cell.floor) == (x, y, floor))
                    .ok_or("native source chest")?
                    .bundle_placement_key
            } else {
                oteryn_world_bundle::bundle::placement_key(floor, x, y, 1).ok_or("placement")?
            };
            let mut placement = world.base().digest().to_vec();
            placement.extend_from_slice(&key.to_be_bytes());
            let target = WorldObjectTarget {
                placement,
                expected_revision: 0,
            };
            let first_result = if wine && index > 0 {
                UseDisposition::NothingToUse
            } else {
                UseDisposition::Committed
            };
            assert_eq!(
                wire_use_targets_retained(
                    &owner,
                    &mut admitted,
                    &[
                        (command, &target),
                        (command, &target),
                        (command + 1, &target)
                    ]
                )
                .await?,
                [
                    (CommandStatus::Accepted, first_result),
                    (CommandStatus::DuplicateReplay, first_result),
                    (CommandStatus::Accepted, UseDisposition::NothingToUse)
                ]
            );
            command += 2;
            let counts: (i64, i64, i64, i64) = sqlx::query_as(
                "SELECT (SELECT count(*) FROM game_reward_claims), \
                 (SELECT count(*) FROM game_character_quest_receipts), \
                 (SELECT count(*) FROM game_character_quest_obligations WHERE state='CONSUMED'), \
                 (SELECT count(*) FROM game_character_quest_obligations WHERE state <> 'CONSUMED')",
            )
            .fetch_one(&h.pool)
            .await?;
            let claims = if wine { 1 } else { index as i64 + 1 };
            let quest_claims = if access_key { 0 } else { claims };
            let quest_receipts =
                setup_quest_receipts + quest_claims + i64::from(matches!(case, Case::Key3520));
            assert_eq!(counts, (claims, quest_receipts, quest_claims, 0));
            let snapshot = h
                .root
                .read_character_quest_state(&authority, fence.character_id)
                .await
                .map_err(debug)?;
            if matches!(case, Case::Key3520) {
                let collection_key = "oteryn:quest-collection/m01c-fanfare-key";
                let collection = catalogue
                    .as_ref()
                    .and_then(|catalogue| catalogue.transition(collection_key))
                    .ok_or("canonical Fanfare key collection")?;
                assert_eq!(collection.quest, quest);
                assert!(!collection.completes);
                let receipts: Vec<(String, bool)> = sqlx::query_as(
                    "SELECT transition_key,completes FROM game_character_quest_receipts",
                )
                .fetch_all(&h.pool)
                .await?;
                assert_eq!(receipts, vec![(collection_key.into(), false)]);
                assert_eq!(
                    snapshot
                        .tracks()
                        .get("oteryn:quest-progress/m01c-fanfare-route"),
                    Some(&1),
                    "the access key records only its canonical noncompletion stage"
                );
                let keys: Vec<(i32, i64, bool)> = sqlx::query_as(
                    "SELECT k.key_number,i.quantity,k.minted_transaction_id=r.transaction_id \
                     FROM game_item_keys k JOIN game_item_instances i USING(item_instance_id) \
                     JOIN game_reward_claim_mint_receipts r USING(item_instance_id) LIMIT 2",
                )
                .fetch_all(&h.pool)
                .await?;
                assert_eq!(keys, vec![(3520, 1, true)]);
                assert!(
                    !snapshot
                        .states()
                        .get(quest)
                        .is_some_and(|state| state.completed)
                );
                assert!(
                    !snapshot
                        .tracks()
                        .contains_key("oteryn:quest-progress/kv/fanfare/claimed")
                );
            } else if matches!(case, Case::Key3800) {
                let minted: (i32, String, i64) = sqlx::query_as(
                    "SELECT k.key_number,i.definition_production_key,i.quantity
                     FROM game_item_keys k JOIN game_item_instances i USING(item_instance_id)
                     JOIN game_reward_claim_mint_receipts r USING(item_instance_id)",
                )
                .fetch_one(&h.pool)
                .await?;
                assert_eq!(minted, (3800, "oteryn:item.tibia.i2970".to_owned(), 1));
                assert!(
                    !snapshot
                        .states()
                        .get(quest)
                        .is_some_and(|state| state.completed)
                );
            } else {
                let state = snapshot.states().get(quest).ok_or("quest state")?;
                assert_eq!(
                    state.completed,
                    matches!(case, Case::Fanfare)
                        || matches!(case, Case::Behemoth) && index == 3
                        || matches!(
                            case,
                            Case::Longsword | Case::GriffinShield | Case::SkullOfRatha
                        ) && index == 2
                        || matches!(
                            case,
                            Case::Koshei
                                | Case::BlackKnight { kill: true }
                                | Case::FireAxeAll
                                | Case::EmperorCookies
                                | Case::EdronGoblin
                                | Case::Draconia
                                | Case::GoblinTemple
                                | Case::CrystalWand
                                | Case::CircleRoom
                                | Case::DemonaRing
                                | Case::DoubleHero
                                | Case::Katana
                        ) && index == 1
                );
            }
            if alawar {
                let (item, quantity) = if position_index == 0 {
                    (3026, 3)
                } else {
                    (3301, 1)
                };
                let reward: (String, i64) = sqlx::query_as(
                    "SELECT i.definition_production_key,i.quantity FROM game_reward_claim_mint_receipts r \
                     JOIN game_item_instances i USING(item_instance_id) WHERE i.definition_production_key=$1",
                )
                .bind(format!("oteryn:item.tibia.i{item}"))
                .fetch_one(&h.pool)
                .await?;
                assert_eq!(reward, (format!("oteryn:item.tibia.i{item}"), quantity));
            }
            if matches!(case, Case::Fanfare) {
                let reward: (String, i64) = sqlx::query_as(
                    "SELECT i.definition_production_key,i.quantity
                     FROM game_reward_claim_mint_receipts r JOIN game_item_instances i USING(item_instance_id)",
                ).fetch_one(&h.pool).await?;
                assert_eq!(reward, ("oteryn:item.tibia.i2955".to_owned(), 1));
            }
            if matches!(case, Case::EdronGoblin) {
                use crate::content::ReferenceItemField::Known;
                let profile = native
                    .item_policy("oteryn:item.tibia.i3054", "definition-r1")
                    .ok_or("admitted Silver Amulet definition")?;
                assert!(matches!(&profile.record().semantics.charges,
                    Known(charges) if charges.count == Known(200)));
                let rewards: Vec<(String, i64, Option<i32>)> = sqlx::query_as(
                    "SELECT i.definition_production_key,i.quantity,t.charges
                     FROM game_reward_claim_mint_receipts r JOIN game_item_instances i USING(item_instance_id)
                     LEFT JOIN game_item_timed_states t USING(item_instance_id)
                     ORDER BY i.definition_production_key",
                ).fetch_all(&h.pool).await?;
                // An unmodified charged instance uses its full definition default.
                let mut expected = vec![("oteryn:item.tibia.i3054".to_owned(), 1, None)];
                if index == 1 {
                    expected.push(("oteryn:item.tibia.i3409".to_owned(), 1, None));
                }
                assert_eq!(rewards, expected);
            }
            if matches!(case, Case::GriffinShield) {
                let roots: Vec<(String, i64)> = sqlx::query_as(
                    "SELECT i.definition_production_key,i.quantity FROM game_reward_claim_mint_receipts r \
                     JOIN game_item_instances i USING(item_instance_id) ORDER BY i.definition_production_key LIMIT 4")
                    .fetch_all(&h.pool).await?;
                let mut expected = Vec::new();
                for selected in 0..=index {
                    let pos = if reverse {
                        choices.len() - selected - 1
                    } else {
                        selected
                    };
                    let key = match pos {
                        0 => "oteryn:item.tibia.i3433",
                        1 => "oteryn:item.tibia.i3313",
                        _ => "oteryn:item.tibia.i3323",
                    };
                    expected.push((key.to_owned(), 1));
                }
                expected.sort();
                assert_eq!(roots, expected);
            }
            if matches!(case, Case::Longsword) {
                let roots: Vec<(String, i64)> = sqlx::query_as(
                    "SELECT i.definition_production_key,i.quantity FROM game_reward_claim_mint_receipts r \
                     JOIN game_item_instances i USING(item_instance_id) ORDER BY i.definition_production_key LIMIT 4")
                    .fetch_all(&h.pool).await?;
                let mut expected = Vec::new();
                let mut bag_claimed = false;
                for selected in 0..=index {
                    let pos = if reverse {
                        choices.len() - selected - 1
                    } else {
                        selected
                    };
                    let key = match pos {
                        0 => "oteryn:item.tibia.i3285",
                        1 => "oteryn:item.tibia.i3004",
                        _ => {
                            bag_claimed = true;
                            "oteryn:item.tibia.i2853"
                        }
                    };
                    expected.push((key.to_owned(), 1));
                }
                expected.sort();
                assert_eq!(roots, expected);
                let children: Vec<(String, i64)> = sqlx::query_as(
                    "SELECT i.definition_production_key,i.quantity FROM game_item_nested_entries e \
                     JOIN game_item_instances i USING(item_instance_id) ORDER BY i.definition_production_key LIMIT 5")
                    .fetch_all(&h.pool).await?;
                assert_eq!(
                    children,
                    if bag_claimed {
                        vec![
                            ("oteryn:item.tibia.i2989".to_owned(), 1),
                            ("oteryn:item.tibia.i3031".to_owned(), 76),
                            ("oteryn:item.tibia.i3147".to_owned(), 3),
                            ("oteryn:item.tibia.i3463".to_owned(), 1),
                        ]
                    } else {
                        Vec::new()
                    }
                );
            }
            if matches!(case, Case::GoblinTemple) {
                let children: Vec<(String, i64)> = sqlx::query_as(
                    "SELECT i.definition_production_key,i.quantity FROM game_item_nested_entries e \
                     JOIN game_item_instances i USING(item_instance_id) ORDER BY i.definition_production_key LIMIT 7")
                    .fetch_all(&h.pool).await?;
                let mut expected = Vec::new();
                for selected in 0..=index {
                    let pos = if reverse {
                        choices.len() - selected - 1
                    } else {
                        selected
                    };
                    let source_items = if pos == 0 {
                        [
                            ("oteryn:item.tibia.i3551", 1),
                            ("oteryn:item.tibia.i1781", 5),
                            ("oteryn:item.tibia.i3031", 50),
                        ]
                    } else {
                        [
                            ("oteryn:item.tibia.i3466", 1),
                            ("oteryn:item.tibia.i2992", 4),
                            ("oteryn:item.tibia.i2874", 1),
                        ]
                    };
                    expected.extend(
                        source_items
                            .into_iter()
                            .map(|(key, qty)| (key.to_owned(), qty)),
                    );
                }
                expected.sort();
                assert_eq!(children, expected);
                let roots: Vec<(String, i64)> = sqlx::query_as(
                    "SELECT i.definition_production_key,i.quantity FROM game_reward_claim_mint_receipts r \
                     JOIN game_item_instances i USING(item_instance_id) LIMIT 3")
                    .fetch_all(&h.pool).await?;
                assert_eq!(
                    roots,
                    vec![("oteryn:item.tibia.i2853".to_owned(), 1); index + 1]
                );
                let fluids: Vec<(i64,i16,bool,bool)> = sqlx::query_as(
                    "SELECT i.quantity,f.fluid_subtype,m.root_transaction_id=r.transaction_id, \
                     f.last_transaction_id=m.transaction_id FROM game_reward_claim_mint_receipts r \
                     JOIN game_item_nested_entries e ON e.parent_item_instance_id=r.item_instance_id \
                     JOIN game_item_instances i ON i.item_instance_id=e.item_instance_id \
                     JOIN game_item_fluid_states f ON f.item_instance_id=i.item_instance_id \
                     JOIN game_item_fluid_reward_mints m ON m.item_instance_id=i.item_instance_id \
                     WHERE i.definition_production_key='oteryn:item.tibia.i2874' LIMIT 2")
                    .fetch_all(&h.pool).await?;
                assert_eq!(
                    fluids,
                    if reverse || index == 1 {
                        vec![(1, 9, true, true)]
                    } else {
                        Vec::new()
                    }
                );
            }
            if matches!(case, Case::Draconia) {
                let children: Vec<(String, i64)> = sqlx::query_as(
                    "SELECT i.definition_production_key,i.quantity FROM game_item_nested_entries e \
                     JOIN game_item_instances i USING(item_instance_id) ORDER BY i.definition_production_key LIMIT 5")
                    .fetch_all(&h.pool).await?;
                let mut expected = Vec::new();
                for selected in 0..=index {
                    let pos = if reverse {
                        choices.len() - selected - 1
                    } else {
                        selected
                    };
                    for item in if pos == 0 {
                        ["oteryn:item.tibia.i3284", "oteryn:item.tibia.i3297"]
                    } else {
                        ["oteryn:item.tibia.i3081", "oteryn:item.tibia.i3051"]
                    } {
                        expected.push((item.to_owned(), 1));
                    }
                }
                expected.sort();
                assert_eq!(children, expected);
                let roots: Vec<(String, i64)> = sqlx::query_as(
                    "SELECT i.definition_production_key,i.quantity FROM game_reward_claim_mint_receipts r \
                     JOIN game_item_instances i USING(item_instance_id) LIMIT 3")
                    .fetch_all(&h.pool).await?;
                assert_eq!(
                    roots,
                    vec![("oteryn:item.tibia.i2853".to_owned(), 1); index + 1]
                );
            }
            if matches!(case, Case::EmperorCookies) {
                let cookies_claimed = !reverse || index == 1;
                let key_claimed = reverse || index == 1;
                let children: Vec<(String, i64)> = sqlx::query_as(
                    "SELECT i.definition_production_key,i.quantity FROM game_item_nested_entries e \
                     JOIN game_item_instances i USING(item_instance_id) ORDER BY i.definition_production_key LIMIT 3")
                    .fetch_all(&h.pool).await?;
                let expected_children = if cookies_claimed {
                    vec![
                        ("oteryn:item.tibia.i2970".to_owned(), 1),
                        ("oteryn:item.tibia.i3598".to_owned(), 27),
                    ]
                } else {
                    Vec::new()
                };
                assert_eq!(children, expected_children);
                let keys: Vec<(i32, String, i64)> = sqlx::query_as(
                    "SELECT k.key_number,i.definition_production_key,i.quantity FROM game_item_keys k \
                     JOIN game_item_instances i USING(item_instance_id) ORDER BY k.key_number LIMIT 3")
                    .fetch_all(&h.pool).await?;
                let mut expected_keys = Vec::new();
                if cookies_claimed {
                    expected_keys.push((3801, "oteryn:item.tibia.i2970".to_owned(), 1));
                }
                if key_claimed {
                    expected_keys.push((3802, "oteryn:item.tibia.i2970".to_owned(), 1));
                }
                assert_eq!(keys, expected_keys);
                let roots: Vec<(String, i64)> = sqlx::query_as(
                    "SELECT i.definition_production_key,i.quantity FROM game_reward_claim_mint_receipts r \
                     JOIN game_item_instances i USING(item_instance_id) ORDER BY i.definition_production_key LIMIT 3")
                    .fetch_all(&h.pool).await?;
                let mut expected_roots = Vec::new();
                if cookies_claimed {
                    expected_roots.push(("oteryn:item.tibia.i2853".to_owned(), 1));
                }
                if key_claimed {
                    expected_roots.push(("oteryn:item.tibia.i2970".to_owned(), 1));
                }
                assert_eq!(roots, expected_roots);
                if index == 1 {
                    let guard: String = sqlx::query_scalar(
                        "SELECT pg_get_functiondef('game_item_key_proven()'::regprocedure)",
                    )
                    .fetch_one(&h.pool)
                    .await?;
                    for arm in [
                        "game_reward_claim_container_item_proven",
                        "game_map_item_mint_receipts",
                        "game_reward_claim_inbox_item_proven",
                        "game_reward_claim_mint_receipts",
                    ] {
                        assert!(guard.contains(arm), "missing key provenance owner: {arm}");
                    }
                    // A completed, earlier bag MINT cannot authorize a fresh key.
                    let forged = sqlx::query(
                        "INSERT INTO game_item_keys(item_instance_id,key_number,minted_transaction_id) \
                         SELECT i.item_instance_id,3800,i.minted_transaction_id \
                         FROM game_reward_claim_mint_receipts r JOIN game_item_instances i USING(item_instance_id) \
                         WHERE i.definition_production_key='oteryn:item.tibia.i2853' LIMIT 1")
                        .execute(&h.pool).await;
                    let Err(sqlx::Error::Database(error)) = forged else {
                        return Err(format!("stale bag key proof must refuse: {forged:?}").into());
                    };
                    assert_eq!(error.code().as_deref(), Some("23514"));
                    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_keys")
                        .fetch_one(&h.pool)
                        .await?;
                    assert_eq!(count, 2);
                }
            }
            if matches!(case, Case::FireAxeBag | Case::FireAxeAll) {
                let bag_claimed = matches!(case, Case::FireAxeBag) || !reverse || index == 1;
                let axe_claimed = matches!(case, Case::FireAxeAll) && (reverse || index == 1);
                let children: Vec<(String, i64)> = sqlx::query_as(
                    "SELECT i.definition_production_key,i.quantity FROM game_item_nested_entries e \
                     JOIN game_item_instances i USING(item_instance_id) ORDER BY i.definition_production_key LIMIT 5")
                    .fetch_all(&h.pool).await?;
                let expected_children = if bag_claimed {
                    vec![
                        ("oteryn:item.tibia.i3028".to_owned(), 7),
                        ("oteryn:item.tibia.i3085".to_owned(), 1),
                        ("oteryn:item.tibia.i3098".to_owned(), 1),
                    ]
                } else {
                    Vec::new()
                };
                assert_eq!(children, expected_children);
                let roots: Vec<(String, i64)> = sqlx::query_as(
                    "SELECT i.definition_production_key,i.quantity FROM game_reward_claim_mint_receipts r \
                     JOIN game_item_instances i USING(item_instance_id) ORDER BY i.definition_production_key LIMIT 3")
                    .fetch_all(&h.pool).await?;
                let mut expected_roots = Vec::new();
                if bag_claimed {
                    expected_roots.push(("oteryn:item.tibia.i2853".to_owned(), 1));
                }
                if axe_claimed {
                    expected_roots.push(("oteryn:item.tibia.i3320".to_owned(), 1));
                }
                assert_eq!(roots, expected_roots);
                for (track, claimed) in [("fireaxe1", bag_claimed), ("fireaxe2", axe_claimed)] {
                    let key = format!("oteryn:quest-progress/kv/{track}/claimed");
                    if claimed {
                        assert_eq!(snapshot.tracks().get(&key), Some(&1));
                    } else {
                        assert!(!snapshot.tracks().contains_key(&key));
                    }
                }
            }
            if matches!(
                case,
                Case::Koshei
                    | Case::BlackKnight { .. }
                    | Case::CrystalWand
                    | Case::CircleRoom
                    | Case::DemonaRing
                    | Case::DoubleHero
                    | Case::Katana
            ) {
                let rewards: Vec<(String, i64)> = sqlx::query_as(
                    "SELECT i.definition_production_key,i.quantity FROM game_reward_claim_mint_receipts r \
                     JOIN game_item_instances i USING(item_instance_id) ORDER BY i.definition_production_key LIMIT 3")
                    .fetch_all(&h.pool).await?;
                let mut expected = Vec::new();
                for selected in 0..=index {
                    let pos = if reverse {
                        choices.len() - selected - 1
                    } else {
                        selected
                    };
                    let (item, count) = if matches!(case, Case::BlackKnight { .. }) {
                        (
                            if pos == 0 {
                                "oteryn:item.tibia.i3381"
                            } else {
                                "oteryn:item.tibia.i3419"
                            },
                            1,
                        )
                    } else if matches!(case, Case::Katana) {
                        (
                            if pos == 0 {
                                "oteryn:item.tibia.i3367"
                            } else {
                                "oteryn:item.tibia.i3300"
                            },
                            1,
                        )
                    } else if matches!(case, Case::DemonaRing) {
                        (
                            if pos == 0 {
                                "oteryn:item.tibia.i3049"
                            } else {
                                "oteryn:item.tibia.i3051"
                            },
                            1,
                        )
                    } else if matches!(case, Case::DoubleHero) {
                        (
                            if pos == 0 {
                                "oteryn:item.tibia.i3039"
                            } else {
                                "oteryn:item.tibia.i3093"
                            },
                            1,
                        )
                    } else if matches!(case, Case::CircleRoom) {
                        (
                            if pos == 0 {
                                "oteryn:item.tibia.i3279"
                            } else {
                                "oteryn:item.tibia.i3323"
                            },
                            1,
                        )
                    } else if matches!(case, Case::CrystalWand) {
                        (
                            if pos == 0 {
                                // UID 6124 mints a bag containing the rune and letter.
                                "oteryn:item.tibia.i2853"
                            } else {
                                "oteryn:item.tibia.i3068"
                            },
                            1,
                        )
                    } else if pos == 0 {
                        ("oteryn:item.tibia.i645", 1)
                    } else {
                        ("oteryn:item.tibia.i3035", 50)
                    };
                    expected.push((item.to_owned(), count));
                }
                expected.sort();
                assert_eq!(rewards, expected);
                if matches!(case, Case::CrystalWand) && (!reverse || index > 0) {
                    let contents: Vec<(String, i64)> = sqlx::query_as(
                        "SELECT i.definition_production_key, i.quantity
                         FROM game_reward_claim_mint_receipts r
                         JOIN game_item_nested_entries e ON e.parent_item_instance_id=r.item_instance_id
                         JOIN game_item_instances i ON i.item_instance_id=e.item_instance_id
                         ORDER BY i.definition_production_key",
                    )
                    .fetch_all(&h.pool)
                    .await?;
                    assert_eq!(
                        contents,
                        [
                            ("oteryn:item.tibia.i11609".to_owned(), 1),
                            ("oteryn:item.tibia.i2835".to_owned(), 1),
                        ]
                    );
                }
            }
            if wine {
                let fluids: Vec<(i64, i16, bool, bool)> = sqlx::query_as(
                    "SELECT i.quantity, f.fluid_subtype, m.root_transaction_id=r.transaction_id, \
                     f.last_transaction_id=m.transaction_id FROM game_reward_claim_mint_receipts r \
                     JOIN game_item_nested_entries e ON e.parent_item_instance_id=r.item_instance_id \
                     JOIN game_item_instances i ON i.item_instance_id=e.item_instance_id \
                     JOIN game_item_fluid_states f ON f.item_instance_id=i.item_instance_id \
                     JOIN game_item_fluid_reward_mints m ON m.item_instance_id=i.item_instance_id \
                     WHERE i.definition_production_key='oteryn:item.tibia.i2874' LIMIT 2")
                    .fetch_all(&h.pool).await?;
                assert_eq!(fluids, vec![(1, 2, true, true)]);
                let children: i64 =
                    sqlx::query_scalar("SELECT count(*) FROM game_item_nested_entries")
                        .fetch_one(&h.pool)
                        .await?;
                assert_eq!(children, 3);
                assert_eq!(
                    snapshot.tracks().get(
                        "oteryn:quest-progress/quest/u7_9/dreamers_challenge/chests_wine/claimed"
                    ),
                    Some(&1)
                );
                assert_eq!(
                    snapshot
                        .tracks()
                        .iter()
                        .filter(|(key, _)| key.ends_with("/claimed"))
                        .count(),
                    1
                );
            }
        }
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        Ok(())
    })
}
async fn walk(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    stream: &mut crate::gameplay_transport::connection::AdmittedSession,
    command: &mut u64,
    position: &mut MovementLocalPosition,
    target: MovementLocalPosition,
    reach: u32,
) -> TestResult {
    use oteryn_protocol_oteryn::world_spatial::{
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDisposition, decode_step_result,
        encode_step_intent,
    };
    assert_eq!(position.floor, target.floor);
    let path = super::desert_earned_route_fixtures::source_path(owner, stream, target, |cell| {
        cell.x.abs_diff(target.x).max(cell.y.abs_diff(target.y)) <= reach
    })
    .await?;
    for (direction, next) in path {
        let reply = super::quest_world_callbacks_fixtures::wire(
            owner,
            stream,
            *command,
            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            encode_step_intent(direction),
        )
        .await?;
        assert_eq!(
            decode_step_result(&reply).map_err(debug)?,
            StepDisposition::Moved
        );
        *command += 1;
        *position = next;
    }
    Ok(())
}
