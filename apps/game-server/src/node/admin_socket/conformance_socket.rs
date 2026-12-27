//! Single-process socket fixture for exercising the production frame reader
//! and transaction executor. The listener's peer admission requires two OS
//! identities and is covered separately by the listener's peer checks.
use super::*;

pub(crate) async fn exchange(
    listener: &UnixListener,
    root: &DurabilityRoot,
    world: &str,
    channel: &str,
    registration: NodeRegistrationFact,
) -> io::Result<()> {
    let (mut stream, reply) = projected_reply(listener, root, world, channel, registration).await?;
    let bytes = serde_json::to_vec(&reply)?;
    if bytes.len() > NODE_ADMIN_MAX_FRAME {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let length = u32::try_from(bytes.len()).map_err(io::Error::other)?;
    timeout(FRAME_TIMEOUT, async {
        stream.write_u32(length).await?;
        stream.write_all(&bytes).await
    })
    .await?
}

// Dropping the returned stream simulates loss after the production executor
// prepared the reply, before the node could write any of its bytes.
pub(crate) async fn projected_reply(
    listener: &UnixListener,
    root: &DurabilityRoot,
    world: &str,
    channel: &str,
    registration: NodeRegistrationFact,
) -> io::Result<(UnixStream, Reply)> {
    let scope = Scope {
        spawn: None,
        raid: None,
        world: world.into(),
        channel: channel.into(),
        registration,
        generation: 1,
        staff_rename_recovery: None,
        value_changes: None,
        messages: None,
        saves: None,
    };
    let (mut stream, _) = listener.accept().await?;
    let request = timeout(FRAME_TIMEOUT, read_request(&mut stream)).await??;
    let reply = timeout(COMMAND_TIMEOUT, execute(root, &scope, request))
        .await
        .unwrap_or(Reply::IssuedUnknown);
    Ok((stream, reply))
}
