use super::*;
use offline_admin::socket::{
    FRAME_TIMEOUT, Incoming, REPLY_BYTES, REQUEST_BYTES, read_frame, receive, verify_peer,
    write_frame,
};
use offline_admin::{OfflineWorldExecutor, Refusal};
use serde::{Deserialize, Serialize};
use std::os::fd::AsFd;
use tokio::{io::AsyncReadExt, net::UnixStream, time::timeout};

#[derive(Serialize, Deserialize)]
pub(super) enum Reply {
    Committed(Committed),
    NotIssued(Refusal),
    ReadFailed,
    IssuedUnknown,
}

impl Reply {
    fn into_result(self) -> Result<Committed, Failure> {
        match self {
            Self::Committed(receipt) => Ok(receipt),
            Self::NotIssued(reason) => Err(Failure::Rejected(format!("NotIssued: {reason:?}"))),
            Self::ReadFailed => Err(Failure::Unavailable("ReadFailed: offline executor".into())),
            Self::IssuedUnknown => Err(unknown()),
        }
    }
}

fn unknown() -> Failure {
    Failure::Ambiguous("IssuedUnknown: use the same retained request to reconcile".into())
}

pub(super) async fn request(
    path: &Path,
    invoking: u32,
    request: &WorldRequest,
) -> Result<Committed, Failure> {
    let unavailable = |_| Failure::Unavailable("ReadFailed: offline executor socket".into());
    let mut stream = timeout(FRAME_TIMEOUT, UnixStream::connect(path))
        .await
        .map_err(unavailable)?
        .map_err(|_| Failure::Unavailable("ReadFailed: offline executor socket".into()))?;
    verify_peer(&stream, invoking)
        .map_err(|_| Failure::Identity("offline executor socket peer is not trusted"))?;
    let bytes = serde_json::to_vec(request).map_err(|err| Failure::Input(err.to_string()))?;
    if bytes.len() > REQUEST_BYTES {
        return Err(Failure::Input("offline request exceeds frame limit".into()));
    }
    timeout(FRAME_TIMEOUT, write_frame(&mut stream, &bytes))
        .await
        .map_err(|_| unknown())?
        .map_err(|_| unknown())?;
    let reply = read_frame(&mut stream, REPLY_BYTES)
        .await
        .map_err(|_| unknown())?;
    serde_json::from_slice::<Reply>(&reply)
        .map_err(|_| unknown())?
        .into_result()
}

pub(crate) async fn serve(config: &OpsConfig, invoking: u32, arguments: Arguments) -> Outcome {
    arguments.finish()?;
    if arguments.words.len() != 1 {
        return Err(Failure::Usage(
            "offline-executor requires an activated socket",
        ));
    }
    // systemd Accept=yes and StandardInput=socket supply the connected peer.
    let unavailable = |_| Failure::Unavailable("ReadFailed: executor socket activation".into());
    let descriptor = std::io::stdin()
        .as_fd()
        .try_clone_to_owned()
        .map_err(unavailable)?;
    let socket = std::os::unix::net::UnixStream::from(descriptor);
    socket.set_nonblocking(true).map_err(unavailable)?;
    let mut stream = UnixStream::from_std(socket).map_err(unavailable)?;
    let incoming = receive(&mut stream, invoking, config.offline_deployment.as_deref())
        .await
        .map_err(|_| Failure::Identity("offline executor socket peer is not trusted"))?;
    let reply = match incoming {
        Incoming::Idle => return Ok(()),
        Incoming::Refused(reason) => Reply::NotIssued(reason),
        Incoming::Request(request) => {
            let (mut input, _) = stream.split();
            let mut extra = [0];
            let closed = async {
                let _ = input.read(&mut extra).await;
            };
            match connect_root(&config.database, invoking).await {
                Ok(root) => {
                    commands::execute(&OfflineWorldExecutor::new(root), config, &request, closed)
                        .await
                }
                Err(_) => Reply::ReadFailed,
            }
        }
    };
    let bytes = serde_json::to_vec(&reply)
        .map_err(|_| Failure::Unavailable("could not encode offline executor reply".into()))?;
    if bytes.len() > REPLY_BYTES {
        return Err(Failure::Unavailable(
            "offline executor reply exceeds frame limit".into(),
        ));
    }
    let _ = timeout(FRAME_TIMEOUT, write_frame(&mut stream, &bytes)).await;
    Ok(())
}
