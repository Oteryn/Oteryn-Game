//! Validate correlated wire results before the registry can publish or hold them.
use super::{
    ExchangeReply, ExchangeReplyDecoder, ExchangeSlot, FeatureCommand, GatedCommandResult,
    SessionError,
};
use oteryn_client_runtime::{cyclopedia_map as map, house};
use oteryn_session::{self as session, CommandStatus, FoundationProtocolError};

#[cfg(any(test, feature = "test-support"))]
mod refused_tests;

pub(super) fn for_slot(slot: ExchangeSlot) -> Option<ExchangeReplyDecoder> {
    use ExchangeSlot as Slot;
    Some(match slot {
        Slot::Stash => super::decode_stash_exchange,
        Slot::Party => |command, reply, _| validate(reply, |body| party(command, body)),
        Slot::Gift => |_, reply, _| {
            validate(reply, |body| {
                session::coin_transfer::decode_reply(body).is_ok_and(|json| {
                    serde_json::from_str::<serde_json::Value>(&json)
                        .is_ok_and(|value| value.is_object())
                })
            })
        },
        #[cfg(bevy_shell)]
        Slot::ManagedMove => |command, reply, _| {
            use session::container_batch::{Reply, Request};
            validate(reply, |body| {
                matches!(
                    (Request::decode(&command.payload), Reply::decode(body)),
                    (Some(Request::Preview { .. }), Some(Reply::Preview(_)))
                        | (Some(Request::Confirm { .. }), Some(Reply::Committed(_)))
                )
            })
        },
        Slot::Highscores => |command, reply, _| validate(reply, |body| highscores(command, body)),
        Slot::ServerInfo => |_, reply, _| {
            validate(reply, |body| {
                session::server_info::Reply::decode(body).is_some()
            })
        },
        Slot::Returner => |command, reply, _| validate(reply, |body| returner(command, body)),
        Slot::CyclopediaMap => {
            |command, reply, _| validate(reply, |body| cyclopedia_map(command, body))
        }
        Slot::Subarea => |command, reply, _| {
            // Replays describe an earlier location. The UI reports their status without
            // reading the old payload.
            if reply.status == CommandStatus::Accepted {
                validate(reply, |body| subarea(command, body))
            } else {
                Ok(ExchangeReply::Feature(reply))
            }
        },
        Slot::Modal => |_, reply, selected| {
            validate(reply, |body| {
                oteryn_client_ui::server_modal_input::decode_reply(
                    selected(oteryn_client_runtime::server_modal::input::CAPABILITY_SERVER_MODAL_INPUT_V1),
                    body,
                )
                .is_ok()
            })
        },
        Slot::ChannelSwitch => |command, reply, _| validate(reply, |body| channel(command, body)),
        Slot::Training => |command, reply, _| validate(reply, |body| training(command, body)),
        Slot::House => {
            |command, reply, selected| validate(reply, |body| house_reply(command, body, selected))
        }
        Slot::Spellbook => |command, reply, _| {
            use oteryn_client_runtime::spell_catalog::spellbook_details::{
                COMMAND_TYPE_SPELLBOOK_QUERY, Page,
            };
            if command.kind == COMMAND_TYPE_SPELLBOOK_QUERY {
                validate(reply, |body| Page::decode(body).is_some())
            } else {
                Ok(ExchangeReply::Feature(reply))
            }
        },
        Slot::Proficiency => {
            |command, reply, selected| validate(reply, |body| proficiency(command, body, selected))
        }
        Slot::CharacterAchievements => |command, reply, _| {
            use oteryn_client_runtime::cyclopedia_character::achievements::{
                AchievementPage, COMMAND_TYPE_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER,
            };
            if command.kind == COMMAND_TYPE_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER
                && reply.status == CommandStatus::DuplicateReplay
                && reply.payload.is_empty()
            {
                // An empty replay is the filtered query's replayed refusal.
                Ok(ExchangeReply::Feature(reply))
            } else {
                validate(reply, |body| AchievementPage::decode(body).is_ok())
            }
        },
        // These have typed transports or supply a projection-specific decoder.
        Slot::AccountAchievements
        | Slot::HouseTransfer
        | Slot::Imbue
        | Slot::ItemMove
        | Slot::PersonalMapMarks
        | Slot::Support
        | Slot::CastConsent
        | Slot::Guild
        | Slot::HirelingCheckout
        | Slot::HouseFurnitureWrap
        | Slot::TaskBoard
        | Slot::Vip => {
            return None;
        }
    })
}

pub(in crate::play) fn support_ack(
    _: &FeatureCommand,
    reply: GatedCommandResult,
    _: &dyn Fn(u32) -> bool,
) -> Result<ExchangeReply, SessionError> {
    validate(reply, |body| body == [1])
}

// The reducer still owns intent checks and presentation. Invalid wire bodies
// never reach it, including when the first-write fence closed before the reply.
fn validate(
    reply: GatedCommandResult,
    valid: impl FnOnce(&[u8]) -> bool,
) -> Result<ExchangeReply, SessionError> {
    if matches!(
        reply.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) && !valid(&reply.payload)
    {
        return Err(SessionError::Protocol(
            FoundationProtocolError::MalformedFrame,
        ));
    }
    Ok(ExchangeReply::Feature(reply))
}

fn party(command: &FeatureCommand, body: &[u8]) -> bool {
    use oteryn_client_runtime::party_skull;
    use session::party;
    match command.kind {
        party::COMMAND_TYPE_PARTY_QUERY | party::COMMAND_TYPE_PARTY_INTENT => {
            party::decode_party_result(body).is_ok()
        }
        party_skull::COMMAND_TYPE_PARTY_SKULL_QUERY => {
            party_skull::decode_party_icons(body).is_ok()
        }
        _ => false,
    }
}

fn highscores(command: &FeatureCommand, body: &[u8]) -> bool {
    use session::highscores_catalogue as catalogue;
    match command.kind {
        catalogue::COMMAND_CATALOGUE => catalogue::decode_catalogue(body).is_ok(),
        catalogue::COMMAND_BATTLEYE_CATALOGUE => catalogue::decode_battleye_catalogue(body).is_ok(),
        _ => session::highscores::decode_highscores_result(body).is_ok(),
    }
}

fn returner(command: &FeatureCommand, body: &[u8]) -> bool {
    use oteryn_client_runtime::daily_reward::{DailyRewardCommand, decode_reply};
    use session::daily_reward::returner;
    match command.kind {
        returner::QUERY => returner::Reply::decode(body).is_ok(),
        returner::CLAIM => decode_reply(DailyRewardCommand::Claim, body).is_ok(),
        _ => false,
    }
}

fn cyclopedia_map(command: &FeatureCommand, body: &[u8]) -> bool {
    if command.kind == map::COMMAND_TYPE_CYCLOPEDIA_SPEED_QUERY {
        return body.len() == 2;
    }
    if map::geometry::decode_request(&command.payload).is_ok() {
        return map::geometry::decode_reply(body).is_ok();
    }
    if command.payload.first() == Some(&128) {
        return map::atlas::Atlas::decode(body).is_ok();
    }
    if map::decode_request(command.kind, &command.payload).is_ok_and(|intent| intent.operation == 5)
    {
        return map::region_atlas::decode(body).is_ok();
    }
    map::decode_result(body).is_ok()
}

fn subarea(command: &FeatureCommand, body: &[u8]) -> bool {
    if command.kind == oteryn_session::COMMAND_TYPE_SUBAREA_QUERY {
        return crate::play::subarea::decode_area(body).is_some();
    }
    matches!(
        map::geometry::decode_reply(body),
        Ok(map::geometry::Reply::Areas(_))
    )
}

fn channel(command: &FeatureCommand, body: &[u8]) -> bool {
    use session::channel_switch;
    if command.kind == channel_switch::COMMAND_TYPE_CHANNEL_LOAD {
        channel_switch::decode_load(body).is_some()
    } else {
        channel_switch::decode_status(body).is_some()
    }
}

fn training(command: &FeatureCommand, body: &[u8]) -> bool {
    use oteryn_client_runtime::raw_feature::{loop_training, training_result};
    if command.kind == loop_training::COMMAND_TYPE_OFFLINE_TRAINING_SKILLS {
        return loop_training::OfflineTrainingSkills::decode(body).is_ok();
    }
    training_result(body).is_some()
}

fn house_reply(command: &FeatureCommand, body: &[u8], selected: &dyn Fn(u32) -> bool) -> bool {
    use session::{
        property_services::{house as protocol, house_sale},
        refusal_detail::{CAPABILITY_COMMAND_REFUSAL_DETAIL_V1, CAPABILITY_REFUSAL_DETAIL_V1},
    };
    let result = || {
        if selected(CAPABILITY_REFUSAL_DETAIL_V1) && selected(CAPABILITY_COMMAND_REFUSAL_DETAIL_V1)
        {
            house::result_with_refusal(body)
                .map(|(disposition, revision, _)| (disposition, revision))
        } else {
            house::result(body)
        }
    };
    // The server refuses a catalogue with the House result in place of the page.
    let refused = || {
        house::result(body).is_ok_and(|(disposition, _)| {
            disposition == protocol::HouseDisposition::Rejected as u64
        })
    };
    match command.kind {
        protocol::COMMAND_TYPE_HOUSE_QUERY => protocol::decode_house_query(&command.payload)
            .is_ok_and(|query| {
                if query.acl.is_some() {
                    // The ACL query can return a typed House refusal in place of a snapshot.
                    protocol::decode_house_acl_snapshot(body).is_ok()
                        || result().is_ok_and(|(disposition, _)| disposition != 1)
                } else {
                    house::page(body).is_ok() || refused()
                }
            }),
        protocol::COMMAND_TYPE_HOUSE_AUCTION_LIST => house::auction_page(body).is_ok() || refused(),
        house_sale::COMMAND => house_sale::decode_reply(body).is_ok(),
        _ => result().is_ok(),
    }
}

fn proficiency(command: &FeatureCommand, body: &[u8], selected: &dyn Fn(u32) -> bool) -> bool {
    use session::{
        weapon_proficiency as prof, weapon_proficiency_receipt as receipt,
        weapon_proficiency_state as state,
    };
    match command.kind {
        prof::COMMAND_TYPE_PROFICIENCY_BROWSE => prof::ProficiencyPage::decode(body).is_some(),
        prof::COMMAND_TYPE_PROFICIENCY_CATALOGUE => {
            prof::ProficiencyCataloguePage::decode(body).is_some()
        }
        state::COMMAND_TYPE_WEAPON_PROFICIENCY_STATE
            if selected(receipt::CAPABILITY_WEAPON_PROFICIENCY_RECEIPT_V1) =>
        {
            receipt::decode_state_with_actor(body).is_some()
        }
        state::COMMAND_TYPE_WEAPON_PROFICIENCY_STATE => state::State::decode(body).is_some(),
        prof::COMMAND_TYPE_PROFICIENCY_SELECT_PERK => prof::SelectPerkReply::decode(body).is_some(),
        kind if GatedCommandResult::is_proficiency_mutation(kind) => {
            prof::ModificationReply::decode(body).is_some()
        }
        receipt::COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT => receipt::Reply::decode(body).is_some(),
        _ => false,
    }
}
