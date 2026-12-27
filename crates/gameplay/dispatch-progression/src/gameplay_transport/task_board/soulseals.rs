//! T114: one-use authorization, authoritative catalogue, and atomic solo entry.

use crate::content::ProjectV2AuthoringProfileData;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::task_board::SoulsealFight;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::task_board::TaskBoardReply;
use oteryn_protocol_oteryn::task_board::soulpit as wire;

pub fn rules() -> wire::EntryRules {
    wire::EntryRules {
        required_level: crate::domain::soulpit::REQUIRED_LEVEL,
        time_limit_seconds: (crate::domain::soulpit::TIME_LIMIT_MICROS / 1_000_000) as u32,
        authorization_ms: (crate::domain::soulpit::SOULSEAL_AUTH_MICROS / 1000) as u32,
    }
}

pub fn refused(reason: &str) -> TaskBoardReply {
    encode(wire::Reply {
        status: wire::Status::Refused,
        balance: None,
        authorization: None,
        next: None,
        total: 0,
        entries: Vec::new(),
        rules: rules(),
        reason: reason.into(),
    })
}

pub fn encode(reply: wire::Reply) -> TaskBoardReply {
    reply
        .encode()
        .map_or(TaskBoardReply::Rejected, TaskBoardReply::Payload)
}

pub fn retain_qualified_fights(
    fights: &mut Vec<SoulsealFight>,
    runtime: &ChannelRuntimeV1,
    native: &NativeGameplayState,
) {
    fights.retain(|fight| {
        native
            .creature_profiles()
            .records
            .iter()
            .find(|r| r.profile.target.key == fight.species)
            .is_some_and(|r| {
                let ProjectV2AuthoringProfileData::Creature(profile) = &r.profile.data else {
                    return false;
                };
                matches!(
                    profile
                        .bestiary
                        .as_ref()
                        .and_then(|bestiary| bestiary.occurrence.as_deref()),
                    Some("common" | "uncommon")
                ) && crate::ai_think::CreatureAiTable::qualify_soulpit_creature(
                    runtime,
                    native,
                    &r.profile.target,
                )
                .is_ok()
            })
    });
}

pub fn select_fight(
    fights: Vec<SoulsealFight>,
    race: u16,
) -> Result<SoulsealFight, TaskBoardReply> {
    fights
        .into_iter()
        .find(|f| f.race == race)
        .ok_or_else(|| refused("Fight is not available"))
}

#[cfg(test)]
#[test]
fn soulseal_fights_admit_common_and_uncommon_occurrences() -> Result<(), String> {
    use crate::foundation::ChannelId;
    use crate::foundation::NodeId;
    use crate::foundation::WorldId;

    fn id(tag: u8) -> [u8; 16] {
        let mut bytes = [tag; 16];
        bytes[6] = 0x70;
        bytes[8] = 0x80;
        bytes
    }

    fn debug(error: impl std::fmt::Debug) -> String {
        format!("{error:?}")
    }

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let world = WorldId::decode(&id(1)).map_err(debug)?;
            let (controller, pin) =
                crate::content::native_gameplay::test_support::activated_with_loot_tables(
                    world, None,
                );
            let native = controller
                .active()
                .and_then(crate::content::ActiveGeneration::native_gameplay)
                .ok_or("native gameplay")?;
            let runtime = ChannelRuntimeV1::from_committed_assignment(
                world,
                ChannelId::decode(&id(2)).map_err(debug)?,
                NodeId::decode(&id(3)).map_err(debug)?,
                1,
                1,
                1,
                "runtime-scope-assignment:1",
                1,
                pin.into_channel_pin(),
            )
            .map_err(debug)?;
            let mut fights = crate::durability::task_board::soulseal_fights(native);
            let sheep = fights
                .iter()
                .find(|fight| fight.species == "oteryn:creature.black_sheep")
                .ok_or("native Black Sheep fight")?
                .race;

            let rare = fights
                .iter()
                .find(|fight| fight.species == "oteryn:creature.cake_golem")
                .ok_or("native Cake Golem fight")?
                .race;

            retain_qualified_fights(&mut fights, &runtime, native);
            assert!(
                fights
                    .iter()
                    .any(|fight| fight.species == "oteryn:creature.rat")
            );
            assert!(select_fight(fights.clone(), sheep).is_ok());
            let offered = fights.iter().any(|fight| fight.race == rare);
            let refused = match select_fight(fights, rare) {
                Err(TaskBoardReply::Payload(bytes)) => {
                    wire::Reply::decode(&bytes).map_err(debug)?.status == wire::Status::Refused
                }
                _ => false,
            };
            assert_eq!(
                (offered, refused),
                (false, true),
                "the very rare Cake Golem must be absent from the catalogue and refused at entry"
            );
            Ok(())
        })
        .map_err(debug)?
        .join()
        .map_err(|_| "Soulseal eligibility scenario panicked".to_owned())?
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoulpitStations<'a> {
    pub leader: (i32, i32, i16),
    pub refusal: &'a str,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static SOULPIT_STATIONS: std::sync::LazyLock<SoulpitStations<'static>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../content/encounters/soulpit-stations.json"
        ))
        .expect("invalid soulpit-stations content")
    });

#[test]
pub fn loads_soulpit_stations() {
    assert!(SOULPIT_STATIONS.leader.2 > 0);
}
