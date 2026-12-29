//! Refusals the server sends as an accepted reply keep the session; malformed replies end it.
use super::*;
use oteryn_session::property_services::house::{HouseDisposition, encode_house_result};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// Both lists of houses, read by `HouseOwner::query_houses` of the server.
fn lists() -> TestResult<[FeatureCommand; 2]> {
    let mut world = [0; 16];
    world[6] = 0x70;
    world[8] = 0x80;
    let town = "oteryn:content.area.city.fixture";
    Ok([
        house::query(world, town, None)?,
        house::auction_query(world, town, None)?,
    ])
}

fn decode(command: &FeatureCommand, detailed: bool, payload: Vec<u8>) -> TestResult<bool> {
    let decoder = for_slot(ExchangeSlot::House).ok_or("the house decoder")?;
    let reply = GatedCommandResult {
        command_id: 1,
        status: CommandStatus::Accepted,
        server_sequence: 1,
        payload,
    };
    Ok(decoder(command, reply, &|_| detailed).is_ok())
}

#[test]
fn a_refused_list_of_houses_keeps_the_session_and_a_malformed_one_ends_it() -> TestResult {
    let refused = encode_house_result(HouseDisposition::Rejected, 0);
    let mut trailing = refused.clone();
    trailing.push(0);
    let malformed = [
        Vec::new(),
        vec![1],
        refused[..refused.len() - 1].to_vec(),
        trailing,
        // Neither of these is an answer to a list.
        encode_house_result(HouseDisposition::Ok, 0),
        encode_house_result(HouseDisposition::Conflict, 0),
    ];
    for command in lists()? {
        // The server adds no refusal detail here, whether or not the session selected it.
        for detailed in [false, true] {
            assert!(
                decode(&command, detailed, refused.clone())?,
                "command {} refused",
                command.kind
            );
            for body in &malformed {
                assert!(
                    !decode(&command, detailed, body.clone())?,
                    "command {}: {body:?}",
                    command.kind
                );
            }
        }
    }
    Ok(())
}
