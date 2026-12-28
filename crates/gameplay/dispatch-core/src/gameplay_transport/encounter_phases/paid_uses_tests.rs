use super::*;
use crate::foundation::{
    ChannelId, CommandId, ConnectionGeneration, GameSessionId, RuntimeScopeRefV1,
    ScopeOwnershipGeneration, WorldId,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn uuid(tag: u8) -> [u8; 16] {
    let mut bytes = [tag; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

fn fence() -> Result<CurrentCharacterItemFence, Box<dyn std::error::Error>> {
    Ok(CurrentCharacterItemFence {
        character_id: crate::domain::CharacterId::from_bytes(uuid(1))
            .map_err(|error| format!("{error:?}"))?,
        game_session_id: GameSessionId::decode(&uuid(2))?,
        connection_generation: ConnectionGeneration::new(1)?,
        character_lease_generation: 1,
        runtime_scope: RuntimeScopeRefV1::channel(
            WorldId::decode(&uuid(3))?,
            ChannelId::decode(&uuid(4))?,
        ),
        scope_ownership_generation: ScopeOwnershipGeneration::new(1)?,
    })
}

fn command(id: u64) -> Result<CommandRef, Box<dyn std::error::Error>> {
    let id = CommandId::new(id).map_err(|error| format!("{error:?}"))?;
    Ok(CommandRef::new(fence()?.game_session_id, id))
}

#[test]
fn a_use_is_lost_only_when_nobody_writes_it() -> TestResult {
    let uses = PaidUses::default();
    let (fence, first) = (fence()?, command(1)?);
    let open = |wire: &[u8]| uses.open(first, wire, fence, PaidEffect::Fight);
    let writer = open(b"use").ok_or("first writer")?;
    assert!(!writer.repeated);
    assert!(uses.lost(8).is_empty(), "its writer still waits");
    let session = first.game_session_id();
    assert!(uses.owes(session), "a use on its way is open");
    assert!(uses.lost_of(session).is_empty());
    drop(writer);
    assert_eq!(uses.lost_of(session).len(), 1);
    let other = GameSessionId::decode(&uuid(9))?;
    assert!(!uses.owes(other) && uses.lost_of(other).is_empty());
    let lost = uses.lost(8).pop().ok_or("lost use")?;
    assert_eq!(lost.wire, b"use");
    assert!(uses.is_lost(&lost));
    // The repeated command takes the use over, so the old view of it decides nothing.
    let writer = open(b"use").ok_or("second writer")?;
    assert!(writer.repeated);
    assert!(!uses.is_lost(&lost));
    drop(writer);
    assert!(!uses.is_lost(&lost), "another attempt was lost");
    assert_eq!(uses.lost(8).len(), 1);
    assert!(open(b"other").is_none(), "one command names one use");
    uses.close(first);
    assert!(!uses.holds(first));
    assert!(!uses.owes(session));
    assert!(uses.lost(8).is_empty());
    Ok(())
}

#[test]
fn a_deferred_use_lets_the_others_go_first() -> TestResult {
    let uses = PaidUses::default();
    for id in 1..=3 {
        uses.open(command(id)?, b"use", fence()?, PaidEffect::Fight)
            .ok_or("open use")?;
    }
    uses.defer(command(1)?);
    let order: Vec<_> = uses.lost(8).iter().map(|open| open.command).collect();
    assert_eq!(order, [command(2)?, command(3)?, command(1)?]);
    assert_eq!(uses.lost(2).len(), 2, "one pass is bounded");
    Ok(())
}
