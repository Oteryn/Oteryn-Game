//! Agent-side routing to the local authenticated GameNode.
use oteryn_admin_contracts::{
    ErrorCode as E, MarketCancelPreviewReceipt, NODE_ADMIN_MAX_FRAME, NodeAdminReply,
    NodeAdminRequest, NodeReceipt, Operation, Preview, Request, parse_json,
};
use serde::Deserialize;
use std::path::PathBuf;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
    time::{Instant, timeout_at},
};

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeAdminConfig {
    pub socket_path: PathBuf,
    pub world_id: String,
    /// Left out when the agent's `nodes` list is empty.
    #[serde(default)]
    pub node_id: String,
    pub node_uid: u32,
}

pub(crate) enum Outcome {
    CharacterDisconnectPending,
    CharacterDisconnectPreview {
        preview: Preview,
    },
    Completed(Box<NodeReceipt>),
    KickPreview {
        generation: String,
        preview: Preview,
    },
    MarketCancelPreview(Box<MarketCancelPreviewReceipt>),
    NotIssued(E),
    ReadFailed,
    IssuedUnknown,
}

pub(crate) async fn execute(
    config: &NodeAdminConfig,
    agent_id: &str,
    request: &Request,
    deadline: Instant,
) -> Outcome {
    let encoded = serde_json::to_vec(&NodeAdminRequest {
        agent_id: agent_id.into(),
        request: request.clone(),
    });
    let Ok(bytes) = encoded else {
        return Outcome::NotIssued(E::AdmInvalidParams);
    };
    if bytes.len() > NODE_ADMIN_MAX_FRAME {
        return Outcome::NotIssued(E::AdmLimitExceeded);
    }
    let Ok(length) = u32::try_from(bytes.len()) else {
        return Outcome::NotIssued(E::AdmLimitExceeded);
    };
    let Ok(Ok(mut stream)) = timeout_at(deadline, UnixStream::connect(&config.socket_path)).await
    else {
        return Outcome::NotIssued(E::AdmTargetUnavailable);
    };
    if !stream
        .peer_cred()
        .is_ok_and(|peer| peer.uid() == config.node_uid)
    {
        return Outcome::NotIssued(E::AdmTargetUnavailable);
    }
    if Instant::now() >= deadline {
        return Outcome::NotIssued(E::AdmExpired);
    }
    let reply = timeout_at(deadline, async {
        stream.write_u32(length).await?;
        stream.write_all(&bytes).await?;
        let length = stream.read_u32().await? as usize;
        if length > NODE_ADMIN_MAX_FRAME {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        let mut bytes = vec![0; length];
        stream.read_exact(&mut bytes).await?;
        Ok::<_, std::io::Error>(bytes)
    })
    .await;
    let Ok(Ok(reply)) = reply else {
        return Outcome::IssuedUnknown;
    };
    match parse_json(&reply).and_then(serde_json::from_value) {
        Ok(NodeAdminReply::CharacterDisconnectPending)
            if !request.dry_run
                && request.operation == Operation::CharacterSessionDisconnect.name() =>
        {
            Outcome::CharacterDisconnectPending
        }
        Ok(NodeAdminReply::CharacterDisconnectPreview { preview })
            if request.dry_run
                && request.operation == Operation::CharacterSessionDisconnect.name() =>
        {
            Outcome::CharacterDisconnectPreview { preview }
        }
        Ok(NodeAdminReply::Completed { receipt })
            if receipt.operation_id == request.admin_operation_id
                && receipt.result.operation().name() == request.operation
                && uuid::Uuid::parse_str(&receipt.ledger_id).is_ok()
                && uuid::Uuid::parse_str(&receipt.request_id).is_ok()
                && crate::policy::timestamp(&receipt.completed_at).is_some()
                && receipt.preview.is_some() == request.dry_run =>
        {
            Outcome::Completed(receipt)
        }
        Ok(NodeAdminReply::KickPreview { result, preview })
            if request.dry_run && request.operation == Operation::PlayerKick.name() =>
        {
            Outcome::KickPreview {
                generation: result.fenced_session_generation.as_str().into(),
                preview,
            }
        }
        Ok(NodeAdminReply::MarketCancelPreview { receipt })
            if request.dry_run
                && request.operation == Operation::MarketOfferCancel.name()
                && receipt.request_id == request.request_id
                && receipt.operation_id == request.admin_operation_id
                && uuid::Uuid::parse_str(&receipt.ledger_id).is_ok()
                && crate::policy::timestamp(&receipt.completed_at).is_some() =>
        {
            Outcome::MarketCancelPreview(receipt)
        }
        Ok(NodeAdminReply::NotIssued { code }) => Outcome::NotIssued(code),
        Ok(NodeAdminReply::ReadFailed) => Outcome::ReadFailed,
        _ => Outcome::IssuedUnknown,
    }
}
