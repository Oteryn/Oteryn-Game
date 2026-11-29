use oteryn_client_runtime::raw_feature::{CommandStatus, FeatureCommand, GatedCommandResult};

type Error = Box<dyn std::error::Error>;

pub(super) struct Exchange {
    pub(super) session: [u8; 16],
    pub(super) request: FeatureCommand,
    pub(super) reply: GatedCommandResult,
}

pub(super) fn read_exchange(directory: &std::path::Path, name: &str) -> Result<Exchange, Error> {
    let bytes = std::fs::read(directory.join(name))?;
    let (session, bytes) = bytes
        .split_first_chunk::<16>()
        .ok_or("P02 session missing")?;
    let (command, bytes) = bytes
        .split_first_chunk::<8>()
        .ok_or("P02 command missing")?;
    let (sequence, bytes) = bytes
        .split_first_chunk::<8>()
        .ok_or("P02 sequence missing")?;
    let (status, bytes) = bytes.split_first_chunk::<4>().ok_or("P02 status missing")?;
    let (capability, bytes) = bytes
        .split_first_chunk::<4>()
        .ok_or("P02 capability missing")?;
    let (kind, bytes) = bytes.split_first_chunk::<4>().ok_or("P02 kind missing")?;
    let (length, bytes) = bytes
        .split_first_chunk::<4>()
        .ok_or("P02 request length missing")?;
    let (request, payload) = bytes
        .split_at_checked(usize::try_from(u32::from_be_bytes(*length))?)
        .ok_or("P02 truncated request")?;
    if u32::from_be_bytes(*status) != CommandStatus::Accepted as u32 {
        return Err(format!("P02 capture {name} has non-accepted envelope").into());
    }
    Ok(Exchange {
        session: *session,
        request: FeatureCommand {
            capability: u32::from_be_bytes(*capability),
            kind: u32::from_be_bytes(*kind),
            payload: request.to_vec(),
        },
        reply: GatedCommandResult {
            command_id: u64::from_be_bytes(*command),
            server_sequence: u64::from_be_bytes(*sequence),
            status: CommandStatus::Accepted,
            payload: payload.to_vec(),
        },
    })
}
