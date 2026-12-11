use super::*;
use offline_admin::OfflineWorldExecutor;
pub(super) use offline_admin::socket::Reply;
use offline_admin::socket::{
    self, FRAME_TIMEOUT, Incoming, REPLY_BYTES, RequestError, receive, write_frame,
};
use std::os::fd::AsFd;
use tokio::{io::AsyncReadExt, net::UnixStream, time::timeout};

fn unknown() -> Failure {
    Failure::Ambiguous("IssuedUnknown: use the same retained request to reconcile".into())
}

pub(super) async fn request(
    path: &Path,
    invoking: u32,
    request: &WorldRequest,
) -> Result<Committed, Failure> {
    match socket::request(path, invoking, request).await {
        Ok(Reply::Committed(receipt)) => Ok(receipt),
        Ok(Reply::NotIssued(reason)) => Err(Failure::Rejected(format!("NotIssued: {reason:?}"))),
        Ok(Reply::ReadFailed) => Err(Failure::Unavailable("ReadFailed: offline executor".into())),
        Err(RequestError::Unavailable) => Err(Failure::Unavailable(
            "ReadFailed: offline executor socket".into(),
        )),
        Err(RequestError::Identity) => Err(Failure::Identity(
            "offline executor socket peer is not trusted",
        )),
        Err(RequestError::InvalidRequest(detail)) => Err(Failure::Input(detail)),
        Ok(Reply::IssuedUnknown) | Err(RequestError::IssuedUnknown) => Err(unknown()),
    }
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
            let (mut input, mut output) = stream.split();
            let mut extra = [0];
            let closed = async {
                let _ = input.read(&mut extra).await;
            };
            match connect_root(&config.database, invoking).await {
                Ok(root) => {
                    commands::execute(
                        &OfflineWorldExecutor::new(root),
                        config,
                        &request,
                        closed,
                        socket::accept(&mut output),
                    )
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
