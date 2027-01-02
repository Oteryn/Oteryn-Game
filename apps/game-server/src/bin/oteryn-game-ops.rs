//! `oteryn-game-ops`: control-plane actions for one GameNode deployment
//! (OPS-NODE-BOOT-01 D2).
//!
//! The tool runs only as root and never as the node's service user. It holds
//! only the control-plane database credential, never registers a GameNode
//! incarnation, and writes the complete request for every database or fence
//! mutation durably under its validated state directory before submitting it.

oteryn_gameplay_domain::content_profile!(include_str!("../../../../content/services/travel/newhaven-start.json"),
    islet: (u16,u16,u8),
);

mod offline;

use oteryn_game_server::character_bootstrap_intent::CharacterInterpretationV1;
use oteryn_game_server::character_recovery_fence::CharacterRecoveryStore;
use oteryn_game_server::content::{
    qualify_native_entry_room, qualify_native_entry_room_from_gameplay_manifest,
};
use oteryn_game_server::durability::DurabilityRoot;
use oteryn_game_server::durability::character_authority::CharacterAuthorityError;
use oteryn_game_server::durability::character_authority::creation_policy::VocationAtCreation;
use oteryn_game_server::durability::content_activation::ContentActivationRequest;
use oteryn_game_server::durability::native_admission_source::{
    DescriptorRegistration, FreshStoreProvenance,
};
use oteryn_game_server::durability::runtime_scope_assignment::{
    AssignmentCommand, AssignmentOutcome, AssignmentPredecessor, AssignmentRequest,
    AssignmentState, BootstrapSecret, ChannelPolicy, ChannelPvpType, ControlActor, LaunchBinding,
    NodeRegistrationFact, OperationKey, ReconcileOutcome, RegistrationError,
    RuntimeScopeAssignmentWriter,
};
use oteryn_game_server::foundation::{ChannelId, NodeId, RuntimeScopeRefV1, WorldId};
use oteryn_game_server::native_admission_source::descriptor::ProducerDescriptor;
use oteryn_game_server::native_admission_source::restore_notice::{
    self, Ack as RestoreAck, RestoreNotice, RestoreNoticeConfig, RestoreNoticeDescriptor,
};
use oteryn_game_server::native_admission_source::runtime_status::{
    certificate_key_conflicts, private_key_conflicts,
};
use oteryn_game_server::native_admission_source::scope_assignment::{
    self, Assignment, Delivery, NotDelivered, ReportConfig, RetryPolicy, Revocation,
    ScopeAssignmentDescriptor,
};
use oteryn_game_server::native_admission_source::store::{MtlsStoreTransport, StoreClient};
use oteryn_game_server::node::config::{DatabaseConfig, NodeConfig, OpsConfig, WorldBundleConfig};
use oteryn_game_server::node::descriptor_facts::{MAX_PEM_BYTES, certificates, descriptor_facts};
use oteryn_game_server::node::operator_files::{
    AssignmentRequestFile, CharacterRecoveryRequestFile, CharacterRestoreRequestFile,
    ContentActivationRequestFile, LaunchAuthorizationFile, MAX_OPERATOR_FILE_BYTES,
    S2AuthorizationFile, WorldCutoverRequestFile, hex, hex_bytes, random_bytes, uuid_v7,
};
use oteryn_game_server::node::secure_file::{self, FileClass};
use oteryn_game_server::node::{StartupError, connect_root, read_file, uuid_bytes, uuid_text};
use rustix::fd::OwnedFd;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitCode;

/// Stable writer registration of this tool (D2).
const WRITER: &str = "oteryn-game-ops";
const FILE_VERSION: u8 = 1;

/// Closed exit codes.
#[derive(Debug)]
enum Failure {
    Usage(&'static str),
    Input(String),
    Identity(&'static str),
    Unavailable(String),
    Rejected(String),
    /// The outcome is unknown; the retained request must be reconciled.
    Ambiguous(String),
}

oteryn_error_codes::error_kinds! {
    /// The registered code of each [`Failure`] and of a malformed `OTERYN_LOG`.
    enum FailureKind {
        Usage = (6001, "OPS_USAGE", InvalidInput, Terminal),
        InputInvalid = (6002, "OPS_INPUT_INVALID", InvalidInput, Terminal),
        IdentityMismatch = (6003, "OPS_IDENTITY_MISMATCH", AuthenticationFailed, SecurityTerminal),
        Unavailable = (6004, "OPS_UNAVAILABLE", DependencyUnavailable, Retryable),
        Rejected = (6005, "OPS_REJECTED", Conflict, Terminal),
        OutcomeAmbiguous = (6006, "OPS_OUTCOME_AMBIGUOUS", InternalUnavailable, Terminal),
        LogSpecInvalid = (6007, "OPS_LOG_SPEC_INVALID", InvalidInput, Terminal),
    }
}

impl Failure {
    /// The registered kind; the match has no wildcard arm.
    fn kind(&self) -> FailureKind {
        match self {
            Self::Usage(_) => FailureKind::Usage,
            Self::Input(_) => FailureKind::InputInvalid,
            Self::Identity(_) => FailureKind::IdentityMismatch,
            Self::Unavailable(_) => FailureKind::Unavailable,
            Self::Rejected(_) => FailureKind::Rejected,
            Self::Ambiguous(_) => FailureKind::OutcomeAmbiguous,
        }
    }

    fn code(&self) -> u8 {
        match self {
            Self::Usage(_) => 2,
            Self::Input(_) => 3,
            Self::Identity(_) => 4,
            Self::Unavailable(_) => 5,
            Self::Rejected(_) => 6,
            Self::Ambiguous(_) => 7,
        }
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (class, detail): (&str, &str) = match self {
            Self::Usage(detail) | Self::Identity(detail) => ("usage", detail),
            Self::Input(detail) => ("input", detail),
            Self::Unavailable(detail) => ("unavailable", detail),
            Self::Rejected(detail) => ("rejected", detail),
            Self::Ambiguous(detail) => ("ambiguous", detail),
        };
        let class = if matches!(self, Self::Identity(_)) {
            "identity"
        } else {
            class
        };
        write!(formatter, "{class}: {detail}")
    }
}

impl From<StartupError> for Failure {
    fn from(error: StartupError) -> Self {
        match error {
            StartupError::Database(_) | StartupError::Schema(_) => {
                Self::Unavailable(error.to_string())
            }
            _ => Self::Input(error.to_string()),
        }
    }
}

type Outcome = Result<(), Failure>;

struct Arguments {
    words: Vec<String>,
    options: BTreeMap<String, String>,
}

impl Arguments {
    fn parse(raw: Vec<String>) -> Result<Self, Failure> {
        let mut words = Vec::new();
        let mut options = BTreeMap::new();
        let mut raw = raw.into_iter();
        while let Some(argument) = raw.next() {
            if let Some(name) = argument.strip_prefix("--") {
                let value = raw.next().ok_or(Failure::Usage("option without value"))?;
                if options.insert(name.to_owned(), value).is_some() {
                    return Err(Failure::Usage("duplicate option"));
                }
            } else {
                words.push(argument);
            }
        }
        Ok(Self { words, options })
    }

    fn take(&mut self, name: &'static str) -> Result<String, Failure> {
        self.options
            .remove(name)
            .ok_or(Failure::Usage("missing required option"))
    }

    fn take_optional(&mut self, name: &str) -> Option<String> {
        self.options.remove(name)
    }

    fn finish(&self) -> Outcome {
        if self.options.is_empty() {
            Ok(())
        } else {
            Err(Failure::Usage("unknown option"))
        }
    }
}

struct Operator {
    config: OpsConfig,
    state: OwnedFd,
    root: DurabilityRoot,
}

fn event(line: &str) {
    println!("{line}");
}

fn decode_uuid(label: &'static str, text: &str) -> Result<[u8; 16], Failure> {
    uuid_bytes(text).ok_or_else(|| Failure::Input(format!("invalid {label}")))
}

fn parse_u64(label: &'static str, text: &str) -> Result<u64, Failure> {
    text.parse()
        .map_err(|_| Failure::Input(format!("invalid {label}")))
}

fn now_seconds() -> Result<i64, Failure> {
    let elapsed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| Failure::Unavailable("clock".into()))?;
    i64::try_from(elapsed.as_secs()).map_err(|_| Failure::Unavailable("clock".into()))
}

impl Operator {
    fn read_state(&self, name: &str) -> Result<Vec<u8>, Failure> {
        self.read_state_optional(name)?
            .ok_or_else(|| Failure::Input(format!("retained file {name}: missing")))
    }

    /// A retained file, or `None` when it does not exist. Node-read files
    /// belong to the service user and all others to root; the owner is taken
    /// from the opened descriptor.
    fn read_state_optional(&self, name: &str) -> Result<Option<Vec<u8>>, Failure> {
        match secure_file::read_in_owned_by_any(
            &self.state,
            name,
            FileClass::Secret,
            &[0, self.config.operator.service_uid],
            MAX_OPERATOR_FILE_BYTES,
        ) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(secure_file::FileError::Missing) => Ok(None),
            Err(error) => Err(Failure::Input(format!("retained file {name}: {error:?}"))),
        }
    }

    fn create_state(&self, name: &str, hand_to: Option<u32>, content: &[u8]) -> Outcome {
        secure_file::create_exclusive(&self.state, name, hand_to, content)
            .map_err(|error| Failure::Input(format!("file {name}: {error:?}")))
    }

    fn actor(&self) -> Result<ControlActor, Failure> {
        // The recorded actor is the authenticated control login (D2).
        ControlActor::new(&self.config.database.username)
            .map_err(|_| Failure::Input("database.username is not a control actor".into()))
    }
}

async fn authorization(operator: &Operator, mut arguments: Arguments) -> Outcome {
    let action = arguments.words.get(1).cloned().unwrap_or_default();
    let name = arguments.take("file")?;
    match action.as_str() {
        "issue" => {
            let binding = arguments.take("binding")?;
            let supersedes = arguments.take_optional("supersedes");
            arguments.finish()?;
            LaunchBinding::new(&binding).map_err(|_| Failure::Input("invalid binding".into()))?;
            if let Some(node) = &supersedes {
                decode_uuid("supersedes", node)?;
            }
            let file = LaunchAuthorizationFile {
                version: FILE_VERSION,
                secret: hex(
                    &random_bytes::<32>().map_err(|_| Failure::Unavailable("randomness".into()))?
                ),
                launch_binding: binding,
                supersedes,
            };
            let bytes = file
                .encode()
                .map_err(|_| Failure::Input("launch file".into()))?;
            // Durable first, handed to the service user, then the mutation.
            operator.create_state(&name, Some(operator.config.operator.service_uid), &bytes)?;
            issue_launch(operator, &file).await
        }
        "reconcile" => {
            arguments.finish()?;
            let file = LaunchAuthorizationFile::decode(&operator.read_state(&name)?)
                .map_err(|_| Failure::Input("launch file".into()))?;
            issue_launch(operator, &file).await
        }
        "revoke" => {
            arguments.finish()?;
            let file = LaunchAuthorizationFile::decode(&operator.read_state(&name)?)
                .map_err(|_| Failure::Input("launch file".into()))?;
            let secret = BootstrapSecret::from_bytes(
                hex_bytes::<32>(&file.secret).map_err(|_| Failure::Input("launch file".into()))?,
            );
            match operator
                .root
                .revoke_node_bootstrap_authorization(&secret)
                .await
            {
                Ok(()) => {}
                Err(RegistrationError::Rejected) => {
                    return Err(Failure::Rejected(
                        "authorization is consumed or unknown".into(),
                    ));
                }
                Err(error) => return Err(Failure::Ambiguous(format!("revocation: {error:?}"))),
            }
            secure_file::remove_in(&operator.state, &name)
                .map_err(|error| Failure::Unavailable(format!("remove {name}: {error:?}")))?;
            event("authorization=revoked file=removed");
            Ok(())
        }
        _ => Err(Failure::Usage("authorization issue|reconcile|revoke")),
    }
}

async fn issue_launch(operator: &Operator, file: &LaunchAuthorizationFile) -> Outcome {
    let secret = BootstrapSecret::from_bytes(
        hex_bytes::<32>(&file.secret).map_err(|_| Failure::Input("launch file".into()))?,
    );
    let binding = LaunchBinding::new(&file.launch_binding)
        .map_err(|_| Failure::Input("launch file".into()))?;
    let supersedes = match &file.supersedes {
        Some(node) => Some(
            NodeId::decode(&decode_uuid("supersedes", node)?)
                .map_err(|_| Failure::Input("supersedes".into()))?,
        ),
        None => None,
    };
    match operator
        .root
        .issue_node_bootstrap_authorization(&secret, &binding, supersedes)
        .await
    {
        Ok(()) => {
            event(&format!(
                "authorization=issued launch_binding={}",
                file.launch_binding
            ));
            Ok(())
        }
        Err(RegistrationError::Rejected) => Err(Failure::Rejected(
            "authorization conflicts with a recorded one, is revoked or names an unknown NodeId"
                .into(),
        )),
        Err(error) => Err(Failure::Ambiguous(format!(
            "issuance outcome unknown ({error:?}); run `authorization reconcile`"
        ))),
    }
}

async fn registration(operator: &Operator, mut arguments: Arguments) -> Outcome {
    if arguments.words.get(1).map(String::as_str) != Some("revoke") {
        return Err(Failure::Usage("registration revoke"));
    }
    let node = decode_uuid("node-id", &arguments.take("node-id")?)?;
    let revision = parse_u64("revision", &arguments.take("revision")?)?;
    arguments.finish()?;
    let fact = NodeRegistrationFact::new(
        NodeId::decode(&node).map_err(|_| Failure::Input("node-id".into()))?,
        revision,
    );
    match operator.root.revoke_node_registration(fact).await {
        Ok(()) => {
            event("registration=revoked");
            Ok(())
        }
        Err(RegistrationError::Rejected) => Err(Failure::Rejected("unknown registration".into())),
        Err(error) => Err(Failure::Ambiguous(format!("revocation: {error:?}"))),
    }
}

fn node_config(service: u32, path: &str) -> Result<NodeConfig, Failure> {
    let document = read_file(
        "--node-config",
        &PathBuf::from(path),
        FileClass::Trusted,
        service,
        oteryn_game_server::node::config::MAX_CONFIG_BYTES,
    )?;
    NodeConfig::parse(&document).map_err(|error| Failure::Input(error.to_string()))
}

/// The descriptor facts derived from the node configuration's producer.
fn node_descriptor(
    operator: &Operator,
    path: &str,
) -> Result<(NodeConfig, DescriptorRegistration), Failure> {
    let service = operator.config.operator.service_uid;
    let node = node_config(service, path)?;
    let platform = &node.platform;
    let roots = read_file(
        "platform.trust_roots_file",
        &platform.trust_roots_file,
        FileClass::Secret,
        service,
        MAX_PEM_BYTES,
    )?;
    let client = read_file(
        "platform.client_certificate_file",
        &platform.client_certificate_file,
        FileClass::Secret,
        service,
        MAX_PEM_BYTES,
    )?;
    let roots =
        certificates(&roots).map_err(|_| Failure::Input("platform.trust_roots_file".into()))?;
    let client = certificates(&client)
        .map_err(|_| Failure::Input("platform.client_certificate_file".into()))?;
    let facts = descriptor_facts(
        &platform.source_authority,
        platform.endpoint,
        &platform.peer_name,
        &roots,
        &client,
    );
    let registration = DescriptorRegistration {
        revision: platform.descriptor_revision,
        facts,
        installed_at: platform.installed_at,
    };
    Ok((node, registration))
}

async fn record_issuance(
    operator: &Operator,
    source_authority: &str,
    descriptor: DescriptorRegistration,
    provenance: Option<FreshStoreProvenance>,
) -> Outcome {
    let revision = descriptor.revision;
    match operator
        .root
        .record_native_source_descriptor_issuance(source_authority, descriptor, provenance)
        .await
    {
        Ok(true) => {
            event(&format!("descriptor_issuance=recorded revision={revision}"));
            Ok(())
        }
        Ok(false) => Err(Failure::Rejected(
            "issuance conflicts, is stale, changes the source authority or precedes fresh-store initialization".into(),
        )),
        Err(error) => Err(Failure::Ambiguous(format!(
            "issuance outcome unknown ({error:?}); re-run with the same inputs"
        ))),
    }
}

async fn s2(operator: &Operator, mut arguments: Arguments) -> Outcome {
    match arguments.words.get(1).map(String::as_str) {
        Some("issue") => {
            let node_config = arguments.take("node-config")?;
            let name = arguments.take("file")?;
            let namespace = arguments.take("namespace")?;
            let authorization = arguments.take("authorization")?;
            arguments.finish()?;
            let (node, descriptor) = node_descriptor(operator, &node_config)?;
            let file = S2AuthorizationFile {
                version: FILE_VERSION,
                namespace,
                authorization,
                source_authority: node.platform.source_authority.clone(),
                initialized_at: now_seconds()?,
                descriptor_revision: descriptor.revision,
                installed_at: descriptor.installed_at,
                descriptor_facts: hex(&descriptor.facts),
            };
            let bytes = file
                .encode()
                .map_err(|_| Failure::Input("S2 file".into()))?;
            operator.create_state(&name, Some(operator.config.operator.service_uid), &bytes)?;
            record_s2_file(operator, &file).await
        }
        Some("reconcile") => {
            let name = arguments.take("file")?;
            arguments.finish()?;
            let file = S2AuthorizationFile::decode(&operator.read_state(&name)?)
                .map_err(|_| Failure::Input("S2 file".into()))?;
            record_s2_file(operator, &file).await
        }
        Some("revision") => {
            // A later descriptor revision: the node configuration's producer,
            // with no fresh-store provenance.
            let node_config = arguments.take("node-config")?;
            arguments.finish()?;
            let (node, descriptor) = node_descriptor(operator, &node_config)?;
            record_issuance(operator, &node.platform.source_authority, descriptor, None).await
        }
        _ => Err(Failure::Usage("s2 issue|reconcile|revision")),
    }
}

async fn record_s2_file(operator: &Operator, file: &S2AuthorizationFile) -> Outcome {
    let facts = decode_facts(&file.descriptor_facts)?;
    record_issuance(
        operator,
        &file.source_authority,
        DescriptorRegistration {
            revision: file.descriptor_revision,
            facts,
            installed_at: file.installed_at,
        },
        Some(FreshStoreProvenance {
            namespace: file.namespace.clone(),
            authorization: file.authorization.clone(),
            source_authority: file.source_authority.clone(),
            initialized_at: file.initialized_at,
        }),
    )
    .await
}

fn decode_facts(text: &str) -> Result<Vec<u8>, Failure> {
    if !text.len().is_multiple_of(2)
        || text.len() > 8192
        || !text.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err(Failure::Input("descriptor facts".into()));
    }
    (0..text.len() / 2)
        .map(|index| {
            hex_bytes::<1>(&text[index * 2..index * 2 + 2])
                .map(|byte| byte[0])
                .map_err(|_| Failure::Input("descriptor facts".into()))
        })
        .collect()
}

async fn character(operator: &Operator, mut arguments: Arguments) -> Outcome {
    match arguments.words.get(1).map(String::as_str) {
        Some("admin") => {
            use oteryn_admin_contracts::{NodeAdminReply, NodeAdminRequest};
            use oteryn_game_server::node::OfflineCharacterAdminReply::{NoEffect, Node};

            let name = arguments.take("request")?;
            let receipt_name = arguments.take("receipt")?;
            let channel = arguments.take("channel")?;
            arguments.finish()?;
            let bytes = operator
                .read_state_optional(&name)?
                .ok_or_else(|| Failure::Input("missing registered admin delivery".into()))?;
            let value = oteryn_admin_contracts::parse_json(&bytes)
                .map_err(|_| Failure::Input("admin delivery".into()))?;
            let envelope: NodeAdminRequest = serde_json::from_value(value)
                .map_err(|_| Failure::Input("admin delivery".into()))?;
            let world = envelope
                .request
                .target
                .world_id
                .as_deref()
                .and_then(uuid_bytes)
                .and_then(|id| WorldId::decode(&id).ok())
                .ok_or_else(|| Failure::Input("admin delivery World".into()))?;
            let channel = uuid_bytes(&channel)
                .and_then(|id| ChannelId::decode(&id).ok())
                .ok_or_else(|| Failure::Input("--channel".into()))?;
            let fence = &operator.config.character;
            let store = CharacterRecoveryStore::open_owned_by(
                &fence.fence_directory,
                fence.authority_scope_id.clone(),
                fence.issuer_identity.clone(),
                operator.config.operator.service_uid,
            )
            .map_err(|_| Failure::Input("character.fence_directory".into()))?;
            let seal = store
                .seal_current()
                .map_err(|_| Failure::Unavailable("character recovery seal".into()))?;
            let reply = oteryn_game_server::node::execute_offline_character_admin(
                &operator.root,
                envelope,
                RuntimeScopeRefV1::Channel {
                    world_id: world,
                    channel_id: channel,
                },
                &seal,
            )
            .await;
            let (encoded, refusal) = match reply {
                Node(NodeAdminReply::Completed { receipt }) => (serde_json::to_vec(&receipt), None),
                NoEffect(receipt) => (serde_json::to_vec(&receipt), Some(receipt.reason)),
                Node(NodeAdminReply::NotIssued { code }) => {
                    return Err(Failure::Rejected(format!("{code:?}")));
                }
                _ => {
                    return Err(Failure::Ambiguous(
                        "re-run with the original registered delivery".into(),
                    ));
                }
            };
            let encoded =
                encoded.map_err(|_| Failure::Ambiguous("admin receipt encoding".into()))?;
            match operator.read_state_optional(&receipt_name)? {
                Some(existing) if existing == encoded => {}
                Some(_) => {
                    return Err(Failure::Input(
                        "receipt file contains a different response".into(),
                    ));
                }
                None => operator.create_state(&receipt_name, None, &encoded)?,
            }
            if let Some(code) = refusal {
                return Err(Failure::Rejected(format!("{code:?}")));
            }
            Ok(())
        }
        Some("fresh-store") => {
            let name = arguments.take("request")?;
            arguments.finish()?;
            // A retained request is reused exactly; otherwise a new one is
            // written durably before the fence advances.
            let request = match operator.read_state_optional(&name)? {
                Some(bytes) => CharacterRecoveryRequestFile::decode(&bytes)
                    .map_err(|_| Failure::Input("recovery request".into()))?,
                None => {
                    let request = CharacterRecoveryRequestFile {
                        version: FILE_VERSION,
                        recovery_event_id: hex(
                            &uuid_v7().map_err(|_| Failure::Unavailable("randomness".into()))?
                        ),
                        issued_at: u64::try_from(now_seconds()?)
                            .map_err(|_| Failure::Unavailable("clock".into()))?,
                    };
                    let bytes = request
                        .encode()
                        .map_err(|_| Failure::Input("recovery request".into()))?;
                    operator.create_state(&name, None, &bytes)?;
                    request
                }
            };
            let event_id = hex_bytes::<16>(&request.recovery_event_id)
                .map_err(|_| Failure::Input("recovery request".into()))?;
            let fence = &operator.config.character;
            let store = CharacterRecoveryStore::open_owned_by(
                &fence.fence_directory,
                fence.authority_scope_id.clone(),
                fence.issuer_identity.clone(),
                operator.config.operator.service_uid,
            )
            .map_err(|error| Failure::Input(format!("character.fence_directory: {error:?}")))?;
            let transition = store
                .authorize_fresh_store(event_id, request.issued_at)
                .map_err(|error| Failure::Rejected(format!("fresh fence: {error:?}")))?;
            match operator
                .root
                .admit_fresh_character_recovery(&transition)
                .await
            {
                Ok(()) => {
                    event("character_recovery=admitted generation=1");
                    Ok(())
                }
                Err(error) => Err(Failure::Ambiguous(format!(
                    "fresh admission: {error:?}; re-run with the same request"
                ))),
            }
        }
        Some("restore") => {
            let name = arguments.take("request")?;
            let restore_point = arguments
                .take("restore-point")?
                .parse::<u64>()
                .map_err(|_| Failure::Input("--restore-point".into()))?;
            let backup_label = arguments.take("backup-label")?;
            let notice_config = arguments.take("notice-config")?;
            let node_config = arguments.take_optional("node-config");
            arguments.finish()?;
            let (notice_config, descriptor) = restore_notice_descriptor(&notice_config)?;
            let mut store_client = node_config
                .as_deref()
                .map(|path| {
                    let service = operator.config.operator.service_uid;
                    restore_store_client(service, path, &notice_config)
                })
                .transpose()?;
            // Reopened services need the login of [store_services]. Refuse here,
            // before the fence moves, rather than halfway through the restore.
            if operator.config.store_services.is_none()
                && operator
                    .root
                    .has_store_service_decision()
                    .await
                    .map_err(|error| Failure::Unavailable(format!("Store services: {error:?}")))?
            {
                return Err(Failure::Input(
                    "this store holds Store service decisions; add [store_services.database] to the ops config".into(),
                ));
            }
            let fence = &operator.config.character;
            let store = CharacterRecoveryStore::open_owned_by(
                &fence.fence_directory,
                fence.authority_scope_id.clone(),
                fence.issuer_identity.clone(),
                operator.config.operator.service_uid,
            )
            .map_err(|error| Failure::Input(format!("character.fence_directory: {error:?}")))?;
            let request = match operator.read_state_optional(&name)? {
                Some(bytes) => {
                    let request = CharacterRestoreRequestFile::decode(&bytes)
                        .map_err(|_| Failure::Input("restore request".into()))?;
                    if request.restore_point != restore_point
                        || request.backup_label != backup_label
                    {
                        return Err(Failure::Input(
                            "restore request inputs differ from retained request".into(),
                        ));
                    }
                    request
                }
                None => {
                    let expected_predecessor = {
                        let seal = store.seal_current().map_err(|error| {
                            Failure::Rejected(format!("restore fence: {error:?}"))
                        })?;
                        // A new request must not advance an unfinished predecessor.
                        operator
                            .root
                            .open_character_authority(&seal)
                            .await
                            .map_err(|error| {
                                Failure::Rejected(format!(
                                    "restore predecessor: {error:?}; finish the previous restore"
                                ))
                            })?;
                        seal.record().recovery_generation
                    };
                    let request = CharacterRestoreRequestFile {
                        version: FILE_VERSION,
                        recovery_event_id: hex(
                            &uuid_v7().map_err(|_| Failure::Unavailable("randomness".into()))?
                        ),
                        issued_at: u64::try_from(now_seconds()?)
                            .map_err(|_| Failure::Unavailable("clock".into()))?,
                        expected_predecessor,
                        restore_point,
                        backup_label,
                    };
                    let bytes = request
                        .encode()
                        .map_err(|_| Failure::Input("restore request".into()))?;
                    operator.create_state(&name, None, &bytes)?;
                    request
                }
            };
            let event_id = hex_bytes::<16>(&request.recovery_event_id)
                .map_err(|_| Failure::Input("restore request".into()))?;
            let generation = request
                .expected_predecessor
                .checked_add(1)
                .ok_or_else(|| Failure::Rejected("restore generation exhausted".into()))?;
            let notice = RestoreNotice {
                source_authority: notice_config.source_authority,
                restore_event_id: event_id,
                restored_generation: request.expected_predecessor,
                new_recovery_generation: generation,
                restore_point: request.restore_point,
                backup_label: request.backup_label,
            };
            restore_notice::encode(&notice).map_err(|_| Failure::Input("restore notice".into()))?;
            let transition = store
                .begin_recovery(request.expected_predecessor, event_id, request.issued_at)
                .map_err(|error| Failure::Rejected(format!("restore fence: {error:?}")))?;
            let policy = restore_notice::RetryPolicy::default();
            let initial = match operator
                .root
                .reconcile_character_restore(
                    transition,
                    &notice,
                    restore_notice::publish_until_recorded(&descriptor, &notice, policy),
                )
                .await
            {
                Ok(report) => report,
                Err(CharacterAuthorityError::Conflict) => {
                    return Err(Failure::Rejected(
                        "restore conflicts with the retained generation or notice; resume the retained request or use the chained procedure".into(),
                    ));
                }
                Err(error) => {
                    return Err(Failure::Ambiguous(format!(
                        "restore admission: {error:?}; re-run with the same request"
                    )));
                }
            };
            let recorded = initial.result.is_ok();
            if matches!(initial.result, Ok(RestoreAck::Reconciling { .. }))
                && let Some(client) = store_client.as_mut()
            {
                let services =
                    oteryn_gameplay_dispatch::gameplay_transport::reopened_store_services(client)
                        .await
                        .map_err(|error| {
                            Failure::Unavailable(format!("{error}; re-run with the same request"))
                        })?
                        .open;
                if !services.is_empty() {
                    return Err(Failure::Unavailable(format!(
                        "{} Store services are reopened; run `character restore-services`, then re-run with the same request",
                        services.len()
                    )));
                }
            }
            let publish = async {
                if matches!(initial.result, Ok(RestoreAck::Reconciling { .. })) {
                    restore_notice::publish_until_acknowledged(&descriptor, &notice, policy).await
                } else {
                    initial
                }
            };
            let report = if recorded && let Some(mut client) = store_client {
                let mut prey = client.take_prey_v2();
                let seal =
                    if prey.is_some() {
                        Some(store.seal_current().map_err(|error| {
                            Failure::Rejected(format!("restore fence: {error:?}"))
                        })?)
                    } else {
                        None
                    };
                let authority =
                    if let Some(seal) = &seal {
                        Some(operator.root.open_character_authority(seal).await.map_err(
                            |error| Failure::Unavailable(format!("restore authority: {error:?}")),
                        )?)
                    } else {
                        None
                    };
                let reconcile_prey = async {
                    let (Some(peer), Some(authority)) = (prey.as_mut(), authority.as_ref()) else {
                        return std::future::pending::<()>().await;
                    };
                    oteryn_gameplay_dispatch::gameplay_transport::run_prey_store_recovery(
                        &operator.root,
                        authority,
                        peer,
                    )
                    .await;
                };
                let report = tokio::select! {
                    report = publish => report,
                    () = reconcile_prey => return Err(Failure::Unavailable("Prey Store reconciliation ended".into())),
                    () = oteryn_gameplay_dispatch::gameplay_transport::run_retained_store_reconciliation(
                        &operator.root, client, generation,
                    ) => return Err(Failure::Unavailable("Store reconciliation ended".into())),
                };
                if matches!(&report.result, Ok(RestoreAck::Acknowledged { .. }))
                    && let (Some(peer), Some(authority)) = (prey.as_mut(), authority.as_ref())
                {
                    oteryn_gameplay_dispatch::gameplay_transport::drain_prey_store_recovery(
                        &operator.root,
                        authority,
                        peer,
                    )
                    .await
                    .map_err(|_| {
                        Failure::Unavailable(
                            "Prey Store receipts remain unresolved; re-run with the same request"
                                .into(),
                        )
                    })?;
                }
                report
            } else {
                publish.await
            };
            match report.result {
                Ok(RestoreAck::Acknowledged { reopened }) => {
                    event(&format!(
                        "character_restore=acknowledged generation={generation} reopened={reopened}"
                    ));
                    Ok(())
                }
                Ok(RestoreAck::Reconciling { .. }) => Err(Failure::Unavailable(
                    "restore notice remains reconciling; Store services may be reopened: check `character restore-services`, then re-run with the same request".into(),
                )),
                Err(error) if error.definite() => Err(Failure::Rejected(format!(
                    "restore notice: {}",
                    error.class()
                ))),
                Err(error) => Err(Failure::Unavailable(format!(
                    "restore notice: {}; re-run with the same request",
                    error.class()
                ))),
            }
        }
        Some("interpretation") => {
            let profile = arguments.take("profile")?;
            let ruleset = arguments.take("ruleset")?;
            let content = arguments.take("content")?;
            let starter = arguments.take("starter")?;
            arguments.finish()?;
            match operator
                .root
                .configure_character_interpretation(&profile, &ruleset, &content, &starter)
                .await
            {
                Ok(revision) => {
                    event(&format!(
                        "character_interpretation=configured revision={revision}"
                    ));
                    Ok(())
                }
                Err(error) => Err(Failure::Rejected(format!(
                    "interpretation refused until generation 1 is admitted ({error:?})"
                ))),
            }
        }
        Some("world-policy") => {
            let world = arguments.take("world")?;
            let value = arguments.take("vocation-at-creation")?;
            let node = arguments.take_optional("node-config");
            arguments.finish()?;
            let world =
                oteryn_game_server::domain::WorldId::from_bytes(decode_uuid("world", &world)?)
                    .map_err(|_| Failure::Input("world".into()))?;
            let value = VocationAtCreation::parse(&value).ok_or_else(|| {
                Failure::Input("--vocation-at-creation is REQUIRED or FORBIDDEN".into())
            })?;
            if value == VocationAtCreation::Forbidden {
                // The choice exists only on the Newhaven islet, so the World has to start there.
                let node = node.ok_or(Failure::Usage("FORBIDDEN needs --node-config"))?;
                let node = node_config(operator.config.operator.service_uid, &node)?;
                // Without the publication Platform would keep sending the refused form.
                if !node.platform.world_creation_policy_enabled {
                    return Err(Failure::Rejected(
                        "platform.world_creation_policy_enabled is off".into(),
                    ));
                }
                if !starts_on_the_newhaven_islet(node.world_bundle.as_ref()) {
                    return Err(Failure::Rejected(
                        "the World does not start on the Newhaven islet".into(),
                    ));
                }
            }
            match operator.root.set_world_creation_policy(world, value).await {
                Ok(revision) => {
                    event(&format!(
                        "world_creation_policy=set vocation_at_creation={} revision={revision}",
                        value.token()
                    ));
                    Ok(())
                }
                Err(CharacterAuthorityError::Rejected) => Err(Failure::Rejected(
                    "unknown World, or FORBIDDEN without the newhaven-starter-r1 interpretation"
                        .into(),
                )),
                Err(error) => Err(Failure::Ambiguous(format!(
                    "world creation policy: {error:?}; retry the same command"
                ))),
            }
        }
        Some("active-interpretation") => {
            arguments.finish()?;
            let active = operator
                .root
                .active_character_interpretation()
                .await
                .map_err(|error| Failure::Unavailable(format!("interpretation: {error:?}")))?;
            event(&active_interpretation_line(active.as_ref()));
            Ok(())
        }
        Some("bootstrap") => {
            // The operator supplies only the intent's operation id; the node
            // reads the intent and current account security itself (D2).
            let socket = arguments.take("socket")?;
            let operation = arguments.take("operation-id")?;
            let version = arguments.take_optional("intent-version");
            arguments.finish()?;
            decode_uuid("operation-id", &operation)?;
            let request = match version.as_deref() {
                None | Some("4") => operation,
                // A node older than contract version 5 answers `rejected`.
                Some("5") => format!("vocationless {operation}"),
                Some(_) => return Err(Failure::Input("--intent-version is 4 or 5".into())),
            };
            let answer = control_request(&socket, &request).await?;
            event(&format!("character_bootstrap={answer}"));
            match answer.as_str() {
                "committed" => Ok(()),
                "rejected" => Err(Failure::Rejected("bootstrap rejected".into())),
                _ => Err(Failure::Ambiguous(
                    "bootstrap unavailable; retry with the same operation id".into(),
                )),
            }
        }
        _ => Err(Failure::Usage(
            "character fresh-store|restore|restore-services|interpretation|active-interpretation|world-policy|bootstrap; keep every node stopped until restore reports acknowledged",
        )),
    }
}

/// Whether new Characters start where the in-game vocation choice is. As the node
/// does, the floor is read without its sign.
fn starts_on_the_newhaven_islet(world: Option<&WorldBundleConfig>) -> bool {
    world.is_some_and(|world| {
        (
            world.start_x,
            world.start_y,
            world.start_floor.unsigned_abs(),
        ) == PROFILE.islet
    })
}

/// The one line `deploy-ops.sh interpretation_check` parses; its tokens hold no spaces.
fn active_interpretation_line(active: Option<&(i64, CharacterInterpretationV1)>) -> String {
    let Some((revision, interpretation)) = active else {
        return "character_interpretation=none".into();
    };
    let [profile, ruleset, content, starter] = interpretation.revisions();
    format!(
        "character_interpretation=active revision={revision} profile={profile} \
         ruleset={ruleset} content={content} starter={starter}"
    )
}

const RESTORE_SERVICES_USAGE: &str = "character restore-services --notice-config <path> \
--node-config <path>: give every Store service that Platform reopened its receipt. Run it when \
`character restore` asks for it, with every node stopped (it refuses while one holds the \
character fence), then re-run `character restore` with \
the same request. It uses the node's runtime login in [store_services.database] of the ops \
config. It decides nothing while a service names a catalogue revision that this build does not \
know: install the build that sold it.";

/// Decide the reopened Store services of a restored store. A process holds one
/// production root and only the runtime login may write these decisions, so it
/// runs before, and instead of, the operator root.
async fn restore_services(
    config: &OpsConfig,
    mut arguments: Arguments,
    connect: impl AsyncFn(&DatabaseConfig) -> Result<DurabilityRoot, Failure>,
) -> Outcome {
    let notice = arguments
        .take("notice-config")
        .map_err(|_| Failure::Usage(RESTORE_SERVICES_USAGE))?;
    let node = arguments
        .take("node-config")
        .map_err(|_| Failure::Usage(RESTORE_SERVICES_USAGE))?;
    arguments.finish()?;
    let services = config.store_services.as_ref().ok_or(Failure::Usage(
        "character restore-services requires the [store_services.database] section",
    ))?;
    let (notice, _) = restore_notice_descriptor(&notice)?;
    let mut client = restore_store_client(config.operator.service_uid, &node, &notice)?;
    let fence = &config.character;
    let store = CharacterRecoveryStore::open_owned_by(
        &fence.fence_directory,
        fence.authority_scope_id.clone(),
        fence.issuer_identity.clone(),
        config.operator.service_uid,
    )
    .map_err(|error| Failure::Input(format!("character.fence_directory: {error:?}")))?;
    // The proof of `character restore`: no node and no other command holds the fence.
    // Sessions of the restored store prove nothing, because the backup can hold them.
    let seal = store
        .seal_exclusive()
        .map_err(|error| Failure::Rejected(format!("restore fence: {error:?}")))?
        .ok_or_else(|| {
            Failure::Rejected(
                "a node or another ops command holds the character fence; stop every node, then re-run the command".into(),
            )
        })?;
    let root = connect(&services.database).await?;
    let authority = root
        .open_character_authority(&seal)
        .await
        .map_err(|error| Failure::Unavailable(format!("restore authority: {error:?}")))?;
    let settled = oteryn_gameplay_dispatch::gameplay_transport::restore_store_services(
        &root,
        &authority,
        &mut client,
    )
    .await
    .map_err(|error| Failure::Unavailable(format!("{error}; re-run the command")))?;
    event(&format!("store_services=settled reopened={settled}"));
    Ok(())
}

fn restore_store_client(
    service: u32,
    path: &str,
    notice: &RestoreNoticeConfig,
) -> Result<StoreClient, Failure> {
    let document = read_file(
        "--node-config",
        &PathBuf::from(path),
        FileClass::Trusted,
        service,
        oteryn_game_server::node::config::MAX_CONFIG_BYTES,
    )?;
    let node = NodeConfig::parse(&document).map_err(|error| Failure::Input(error.to_string()))?;
    let platform = &node.platform;
    if platform.store.is_none() {
        return Err(Failure::Input(
            "--node-config missing [platform.store]".into(),
        ));
    }
    if platform.endpoint != notice.endpoint || platform.peer_name != notice.peer_name {
        return Err(Failure::Input(
            "restore and Store must use the same Platform peer".into(),
        ));
    }
    let read = |label, path: &std::path::Path| {
        read_file(label, path, FileClass::Secret, service, MAX_PEM_BYTES)
    };
    let roots = certificates(&read(
        "platform.trust_roots_file",
        &platform.trust_roots_file,
    )?)
    .map_err(|_| Failure::Input("platform.trust_roots_file".into()))?;
    let client = certificates(&read(
        "platform.client_certificate_file",
        &platform.client_certificate_file,
    )?)
    .map_err(|_| Failure::Input("platform.client_certificate_file".into()))?;
    let gameplay_chain = certificates(&read(
        "listener.certificate_chain_file",
        &node.listener.certificate_chain_file,
    )?)
    .map_err(|_| Failure::Input("listener.certificate_chain_file".into()))?;
    let (store, _) = oteryn_game_server::node::serve::store_descriptor(
        &node,
        &(platform.endpoint.ip().to_string(), platform.endpoint.port()),
        &roots,
        &gameplay_chain,
        |label, path, max| read_file(label, path, FileClass::Secret, service, max),
    )
    .map_err(|error| Failure::Input(error.to_string()))?;
    let store =
        store.ok_or_else(|| Failure::Input("--node-config missing [platform.store]".into()))?;
    let prey = if let Some(prey) = &platform.prey_store_v2 {
        let invalid = || Failure::Input("platform.prey_store_v2 identity".into());
        let chain = certificates(&read(
            "platform.prey_store_v2.client_certificate_file",
            &prey.client_certificate_file,
        )?)
        .map_err(|_| invalid())?;
        let own = webpki::EndEntityCert::try_from(chain.first().ok_or_else(invalid)?)
            .map_err(|_| invalid())?;
        let restore_chain = certificates(&read(
            "restore.client_certificate_file",
            &notice.client_certificate_file,
        )?)
        .map_err(|_| invalid())?;
        for other in [&client, &restore_chain] {
            let other = webpki::EndEntityCert::try_from(other.first().ok_or_else(invalid)?)
                .map_err(|_| invalid())?;
            if own.subject() == other.subject()
                || own.subject_public_key_info() == other.subject_public_key_info()
            {
                return Err(invalid());
            }
        }
        let key = PrivateKeyDer::from_pem_slice(&read(
            "platform.prey_store_v2.client_key_file",
            &prey.client_key_file,
        )?)
        .map_err(|_| invalid())?;
        let descriptor = ProducerDescriptor::new(
            prey.source_authority.clone(),
            (platform.endpoint.ip().to_string(), platform.endpoint.port()),
            platform.peer_name.clone(),
            platform.peer_name.clone(),
            roots.clone(),
            chain,
            key,
        )
        .map_err(|_| invalid())?;
        Some(
            oteryn_game_server::native_admission_source::store::prey_v2::Client::new(
                Box::new(MtlsStoreTransport::new(descriptor)),
                prey.source_authority.clone(),
                prey.world_id.clone(),
                false,
            ),
        )
    } else {
        None
    };
    Ok(oteryn_game_server::node::serve::store_client(&store).with_prey_v2(prey))
}

fn restore_notice_descriptor(
    path: &str,
) -> Result<(RestoreNoticeConfig, RestoreNoticeDescriptor), Failure> {
    let invalid = |key: &str| Failure::Input(format!("--notice-config {key}"));
    let document = read_file(
        "--notice-config",
        std::path::Path::new(path),
        FileClass::Trusted,
        0,
        restore_notice::CONFIG_BYTES,
    )?;
    let config = RestoreNoticeConfig::parse(&document).map_err(|_| invalid("document"))?;
    let roots = certificates(&read_file(
        "trust_roots_file",
        &config.trust_roots_file,
        FileClass::Trusted,
        0,
        MAX_PEM_BYTES,
    )?)
    .map_err(|_| invalid("trust_roots_file"))?;
    let chain = certificates(&read_file(
        "client_certificate_file",
        &config.client_certificate_file,
        FileClass::Trusted,
        0,
        MAX_PEM_BYTES,
    )?)
    .map_err(|_| invalid("client_certificate_file"))?;
    let key = PrivateKeyDer::from_pem_slice(&read_file(
        "client_key_file",
        &config.client_key_file,
        FileClass::Secret,
        0,
        MAX_PEM_BYTES,
    )?)
    .map_err(|_| invalid("client_key_file"))?;
    let descriptor = RestoreNoticeDescriptor::new(
        (config.endpoint.ip().to_string(), config.endpoint.port()),
        config.peer_name.clone(),
        roots,
        chain,
        key,
        &[],
    )
    .map_err(|_| invalid("identity"))?;
    Ok((config, descriptor))
}

/// One bounded request over the node's local control socket.
async fn control_request(socket: &str, operation: &str) -> Result<String, Failure> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let exchange = async {
        let mut stream = tokio::net::UnixStream::connect(socket).await.ok()?;
        stream
            .write_all(format!("{operation}\n").as_bytes())
            .await
            .ok()?;
        stream.shutdown().await.ok()?;
        let mut answer = Vec::new();
        (&mut stream).take(64).read_to_end(&mut answer).await.ok()?;
        String::from_utf8(answer).ok()
    };
    match tokio::time::timeout(std::time::Duration::from_secs(60), exchange).await {
        Ok(Some(answer)) => Ok(answer.trim_end().to_owned()),
        _ => Err(Failure::Ambiguous(
            "control socket exchange failed; retry with the same operation id".into(),
        )),
    }
}

fn scope_of(world: &str, channel: &str) -> Result<RuntimeScopeRefV1, Failure> {
    Ok(RuntimeScopeRefV1::channel(
        WorldId::decode(&decode_uuid("world", world)?)
            .map_err(|_| Failure::Input("world".into()))?,
        ChannelId::decode(&decode_uuid("channel", channel)?)
            .map_err(|_| Failure::Input("channel".into()))?,
    ))
}

fn assignment_policy(file: &AssignmentRequestFile) -> Result<ChannelPolicy, Failure> {
    if file.instance_id.is_some() && (file.pvp_type.is_some() || file.player_capacity.is_some()) {
        return Err(Failure::Usage(
            "Instance assignments have no Channel policy",
        ));
    }
    if file.command == "revoke" && file.player_capacity.is_some() {
        return Err(Failure::Usage("revoke has no player capacity"));
    }
    let pvp_type = match file.pvp_type.as_deref() {
        None => Ok(None),
        Some(_) if file.command == "revoke" => Err(Failure::Usage("revoke has no PvP type")),
        Some("OPEN_PVP") => Ok(Some(ChannelPvpType::Open)),
        Some("OPTIONAL_PVP") => Ok(Some(ChannelPvpType::Optional)),
        Some(_) => Err(Failure::Usage(
            "--pvp-type requires OPTIONAL_PVP or OPEN_PVP",
        )),
    }?;
    Ok(ChannelPolicy {
        pvp_type,
        player_capacity: file.player_capacity,
    })
}

fn request_of(file: &AssignmentRequestFile) -> Result<AssignmentRequest, Failure> {
    let invalid = || Failure::Input("assignment request".into());
    let scope = assignment_scope(
        &file.world_id,
        file.channel_id.as_deref(),
        file.instance_id.as_deref(),
    )?;
    let predecessor = || -> Result<AssignmentPredecessor, Failure> {
        Ok(AssignmentPredecessor {
            ownership_generation: file.predecessor_generation.ok_or_else(invalid)?,
            source_revision: file.predecessor_source_revision.ok_or_else(invalid)?,
            runtime_guard_publication_revision: file.predecessor_guard_publication_revision,
        })
    };
    let target = || -> Result<NodeRegistrationFact, Failure> {
        let node = decode_uuid(
            "target",
            file.target_node_id.as_deref().ok_or_else(invalid)?,
        )?;
        Ok(NodeRegistrationFact::new(
            NodeId::decode(&node).map_err(|_| invalid())?,
            file.target_registration_revision.ok_or_else(invalid)?,
        ))
    };
    let command = match file.command.as_str() {
        "assign" => AssignmentCommand::Assign {
            scope,
            target: target()?,
        },
        "replace" => AssignmentCommand::Replace {
            scope,
            predecessor: predecessor()?,
            target: target()?,
        },
        "revoke" => AssignmentCommand::Revoke {
            scope,
            predecessor: predecessor()?,
        },
        _ => return Err(invalid()),
    };
    Ok(AssignmentRequest {
        operation_key: OperationKey::from_bytes(
            hex_bytes::<32>(&file.operation_key).map_err(|_| invalid())?,
        ),
        actor: ControlActor::new(&file.actor).map_err(|_| invalid())?,
        command,
    })
}

fn assignment_scope(
    world: &str,
    channel: Option<&str>,
    instance: Option<&str>,
) -> Result<RuntimeScopeRefV1, Failure> {
    match (channel, instance) {
        (Some(channel), None) => scope_of(world, channel),
        (None, Some(instance)) => RuntimeScopeRefV1::instance(
            WorldId::decode(&decode_uuid("world", world)?)
                .map_err(|_| Failure::Input("world".into()))?,
            decode_uuid("instance", instance)?,
        )
        .map_err(|_| Failure::Input("instance".into())),
        _ => Err(Failure::Usage(
            "assignment requires exactly one --channel or --instance",
        )),
    }
}

/// The ownership-authority reporting channel (`--report-config`, runtime-status
/// contract §5). Without it, reporting is disabled and assignment behaves as
/// before (§15).
struct Reporter {
    config: ReportConfig,
    descriptor: ScopeAssignmentDescriptor,
}

fn reporter(
    operator_uid: u32,
    service: u32,
    path: Option<String>,
    node_config: Option<String>,
    read_file: impl Fn(
        &'static str,
        &std::path::Path,
        FileClass,
        u32,
        usize,
    ) -> Result<Vec<u8>, StartupError>,
) -> Result<Option<Reporter>, Failure> {
    let Some(path) = path else {
        return match node_config {
            None => Ok(None),
            Some(_) => Err(Failure::Usage("--node-config requires --report-config")),
        };
    };
    let node_config =
        node_config.ok_or(Failure::Usage("--report-config requires --node-config"))?;
    let invalid = |key: &str| Failure::Input(format!("--report-config {key}"));
    let document = read_file(
        "--report-config",
        std::path::Path::new(&path),
        FileClass::Trusted,
        operator_uid,
        scope_assignment::CONFIG_BYTES,
    )?;
    let config = ReportConfig::parse(&document).map_err(|_| invalid("document"))?;
    let pem = |key: &'static str, path: &std::path::Path, class| {
        read_file(key, path, class, operator_uid, MAX_PEM_BYTES)
    };
    let roots = certificates(&pem(
        "trust_roots_file",
        &config.trust_roots_file,
        FileClass::Trusted,
    )?)
    .map_err(|_| invalid("trust_roots_file"))?;
    let chain = certificates(&pem(
        "client_certificate_file",
        &config.client_certificate_file,
        FileClass::Trusted,
    )?)
    .map_err(|_| invalid("client_certificate_file"))?;
    let key = PrivateKeyDer::from_pem_slice(&pem(
        "client_key_file",
        &config.client_key_file,
        FileClass::Secret,
    )?)
    .map_err(|_| invalid("client_key_file"))?;
    // Compare required producer identities and any available locator identity.
    let service_pem = |key: &'static str, path: &std::path::Path, class| {
        read_file(key, path, class, service, MAX_PEM_BYTES)
    };
    let node = NodeConfig::parse(&read_file(
        "--node-config",
        &PathBuf::from(node_config),
        FileClass::Trusted,
        service,
        oteryn_game_server::node::config::MAX_CONFIG_BYTES,
    )?)
    .map_err(|error| Failure::Input(error.to_string()))?;
    let status = node.platform.runtime_status.as_ref().ok_or_else(|| {
        Failure::Input("--node-config platform.runtime_status is required for reporting".into())
    })?;
    // The node's Platform channel and epoch (§3), so both reports reach the
    // same Platform and can match.
    let node_roots = certificates(&service_pem(
        "platform.trust_roots_file",
        &node.platform.trust_roots_file,
        FileClass::Trusted,
    )?)
    .map_err(|_| Failure::Input("platform.trust_roots_file".into()))?;
    let set = |certificates: &[CertificateDer<'static>]| {
        certificates
            .iter()
            .map(|certificate| certificate.as_ref().to_vec())
            .collect::<std::collections::BTreeSet<_>>()
    };
    if !config.matches_node_channel(
        node.platform.endpoint,
        &node.platform.peer_name,
        status.assignment_epoch,
    ) || set(&roots) != set(&node_roots)
    {
        return Err(Failure::Input(
            "--report-config endpoint, peer_name, trust roots or assignment_epoch differ \
             from --node-config platform and platform.runtime_status"
                .into(),
        ));
    }
    let mut others = Vec::new();
    // Every configured node host's certificate is required (§3), and each
    // must be the certificate of the identity it is configured for (§5).
    for (identity, path) in &config.node_certificate_files {
        let chain = certificates(&pem("node_certificate_files", path, FileClass::Trusted)?)
            .map_err(|_| invalid("node_certificate_files"))?;
        if !chain
            .first()
            .is_some_and(|leaf| scope_assignment::certificate_has_node_identity(leaf, identity))
        {
            return Err(Failure::Input(
                "node_certificate_files: a certificate DNS SAN differs from its node identity"
                    .into(),
            ));
        }
        others.push(chain);
    }
    let mut public_leaves = Vec::new();
    for path in &config.other_producer_certificate_files {
        public_leaves.push(
            certificates(&pem(
                "other_producer_certificate_files",
                path,
                FileClass::Trusted,
            )?)
            .map_err(|_| invalid("other_producer_certificate_files"))?,
        );
    }
    let mut others = scope_report_producer_leaves(&node.platform, &service_pem, others)?;
    let (locator_certificate, locator_key) = node.platform.recovery_locator_credential_files();
    let locator_chain = if let Some(path) = locator_certificate {
        if same_credential_file(path, &config.client_certificate_file) {
            Some(chain.clone())
        } else {
            locator_pem(
                &service_pem,
                "platform.recovery_locator.client_certificate_file",
                path,
            )?
            .and_then(|pem| certificates(&pem).ok())
        }
    } else {
        None
    };
    let locator_key = if let Some(path) = locator_key {
        if same_credential_file(path, &config.client_key_file) {
            Some(key.clone_key())
        } else {
            locator_pem(
                &service_pem,
                "platform.recovery_locator.client_key_file",
                path,
            )?
            .and_then(|pem| PrivateKeyDer::from_pem_slice(&pem).ok())
        }
    } else {
        None
    };
    let locator_chain_ref = locator_chain.as_deref().unwrap_or_default();
    let locator_matches = |peers: &[&[CertificateDer<'_>]]| {
        certificate_key_conflicts(locator_chain_ref, peers)
            || locator_key
                .as_ref()
                .is_some_and(|key| private_key_conflicts(key.clone_key(), peers))
    };
    // The public list can contain an exact copy of the locator leaf during
    // key rotation. Keep every entry in the authority comparison below.
    let locator_leaf = locator_chain_ref.first();
    let other_public = public_leaves
        .iter()
        .map(Vec::as_slice)
        .filter(|public| public.first() != locator_leaf);
    let peers = std::iter::once(chain.as_slice())
        .chain(others.iter().map(Vec::as_slice))
        .chain(other_public)
        .collect::<Vec<_>>();
    if locator_matches(&peers) {
        return Err(invalid("client identity"));
    }
    others.extend(public_leaves);
    let others: Vec<&[CertificateDer<'static>]> = others.iter().map(Vec::as_slice).collect();
    // Its own identity, never another producer's (contract §3).
    let descriptor = ScopeAssignmentDescriptor::new(
        (config.endpoint.ip().to_string(), config.endpoint.port()),
        config.peer_name.clone(),
        roots,
        chain,
        key,
        &others,
    )
    .map_err(|_| invalid("client identity"))?;
    Ok(Some(Reporter { config, descriptor }))
}

fn same_credential_file(left: &std::path::Path, right: &std::path::Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    left == right
        || std::fs::symlink_metadata(left)
            .ok()
            .zip(std::fs::symlink_metadata(right).ok())
            .is_some_and(|(left, right)| (left.dev(), left.ino()) == (right.dev(), right.ino()))
}

fn locator_pem(
    read: &impl Fn(&'static str, &std::path::Path, FileClass) -> Result<Vec<u8>, StartupError>,
    field: &'static str,
    path: &std::path::Path,
) -> Result<Option<Vec<u8>>, Failure> {
    match read(field, path, FileClass::Secret) {
        Ok(pem) => Ok(Some(pem)),
        Err(StartupError::File {
            error: secure_file::FileError::Missing,
            ..
        }) => Ok(None),
        // The required-file reader reports a missing entry as unavailable.
        // Confirm absence without suppressing ownership or mode errors.
        Err(StartupError::File {
            error: secure_file::FileError::Unavailable,
            ..
        }) if std::fs::symlink_metadata(path)
            .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound) =>
        {
            Ok(None)
        }
        Err(error) => Err(error.into()),
    }
}

fn scope_report_producer_leaves(
    platform: &oteryn_game_server::node::config::PlatformConfig,
    service_pem: &impl Fn(&'static str, &std::path::Path, FileClass) -> Result<Vec<u8>, StartupError>,
    mut leaves: Vec<Vec<CertificateDer<'static>>>,
) -> Result<Vec<Vec<CertificateDer<'static>>>, Failure> {
    let status = platform.runtime_status.as_ref().ok_or_else(|| {
        Failure::Input("--node-config platform.runtime_status is required for reporting".into())
    })?;
    let producer = |key: &'static str, path: &std::path::Path| {
        certificates(&service_pem(key, path, FileClass::Secret)?)
            .map_err(|_| Failure::Input(key.into()))
    };
    leaves.extend([
        producer(
            "platform.client_certificate_file",
            &platform.client_certificate_file,
        )?,
        producer(
            "platform.runtime_status.client_certificate_file",
            &status.client_certificate_file,
        )?,
    ]);
    Ok(leaves)
}

/// Retained state files, so the identity binding is independent of the
/// database.
trait StateFiles {
    fn read_optional(&self, name: &str) -> Result<Option<Vec<u8>>, Failure>;
    fn create(&self, name: &str, content: &[u8]) -> Outcome;
}

impl StateFiles for Operator {
    fn read_optional(&self, name: &str) -> Result<Option<Vec<u8>>, Failure> {
        self.read_state_optional(name)
    }

    fn create(&self, name: &str, content: &[u8]) -> Outcome {
        self.create_state(name, None, content)
    }
}

/// Retained node identity of one registered holder, so a re-send derives the
/// same body from the durable row.
fn identity_file(holder: &NodeRegistrationFact) -> String {
    format!(
        "scope-report-identity-{}-{}",
        hex(holder.node_id().as_bytes()),
        holder.registration_revision()
    )
}

/// The identity offered with one operation, until that operation commits.
fn staged_identity_file(operation_key: &str) -> String {
    format!("scope-report-identity-staged-{operation_key}")
}

fn read_identity(files: &impl StateFiles, name: &str) -> Result<Option<String>, Failure> {
    files
        .read_optional(name)?
        .map(|bytes| {
            String::from_utf8(bytes).map_err(|_| Failure::Input(format!("retained file {name}")))
        })
        .transpose()
}

fn identity_differs() -> Failure {
    Failure::Rejected("node identity differs from the identity bound to this registration".into())
}

/// The identity bound to `holder`, binding `offered` on first use. A
/// different identity for an already bound holder rejects.
fn bind_identity(
    files: &impl StateFiles,
    holder: &NodeRegistrationFact,
    offered: Option<String>,
) -> Result<Option<String>, Failure> {
    let name = identity_file(holder);
    match (read_identity(files, &name)?, offered) {
        (Some(retained), Some(offered)) if retained != offered => Err(identity_differs()),
        (Some(retained), _) => Ok(Some(retained)),
        (None, Some(offered)) => {
            files.create(&name, offered.as_bytes())?;
            Ok(Some(offered))
        }
        (None, None) => Ok(None),
    }
}

/// Stages `offered` with the operation before anything is written. It becomes
/// the holder's binding only when that operation commits (`promote_identity`),
/// so a rejected or failed operation binds nothing.
fn stage_identity(
    files: &impl StateFiles,
    operation_key: &str,
    holder: &NodeRegistrationFact,
    offered: &str,
) -> Outcome {
    if read_identity(files, &identity_file(holder))?.is_some_and(|retained| retained != offered) {
        return Err(identity_differs());
    }
    files.create(&staged_identity_file(operation_key), offered.as_bytes())
}

/// Binds the identity staged with a committed operation to its holder.
fn promote_identity(
    files: &impl StateFiles,
    operation_key: &str,
    holder: &NodeRegistrationFact,
) -> Outcome {
    if let Some(staged) = read_identity(files, &staged_identity_file(operation_key))? {
        bind_identity(files, holder, Some(staged))?;
    }
    Ok(())
}

/// The target holder of an assign or replace request.
fn target_holder(file: &AssignmentRequestFile) -> Result<Option<NodeRegistrationFact>, Failure> {
    let (Some(node), Some(revision)) = (&file.target_node_id, file.target_registration_revision)
    else {
        return Ok(None);
    };
    Ok(Some(NodeRegistrationFact::new(
        NodeId::decode(&decode_uuid("node-id", node)?)
            .map_err(|_| Failure::Input("node-id".into()))?,
        revision,
    )))
}

/// Reports a committed assignment, replacement or revocation.
async fn report_committed(
    operator: &Operator,
    reporter: Option<&Reporter>,
    file: &AssignmentRequestFile,
) -> Outcome {
    let Some(reporter) = reporter else {
        return Ok(());
    };
    let channel = file.channel_id.as_deref().ok_or(Failure::Usage(
        "Instance assignments have no Platform report",
    ))?;
    if file.command != "revoke"
        && let Some(holder) = target_holder(file)?
    {
        promote_identity(operator, &file.operation_key, &holder)?;
    }
    report(operator, reporter, &file.world_id, channel, None).await
}

/// Canonical scope text and the scope itself.
fn canonical_scope(
    world: &str,
    channel: &str,
) -> Result<(String, String, RuntimeScopeRefV1), Failure> {
    let scope = scope_of(world, channel)?;
    Ok((
        uuid_text(&decode_uuid("world", world)?),
        uuid_text(&decode_uuid("channel", channel)?),
        scope,
    ))
}

/// `ReportScopeAssignmentV1` of the current durable assignment, or
/// `ReportScopeRevocationV1` of a revoked scope (§16.1). The body is derived
/// only from the durable row, the bound node identity (an assignment only) and
/// the declared epoch, so a re-send is byte-identical. A failed report leaves the Game
/// assignment authoritative; the epoch is never raised here (§1.1, U16).
async fn report(
    operator: &Operator,
    reporter: &Reporter,
    world: &str,
    channel: &str,
    offered: Option<String>,
) -> Outcome {
    let (world_id, channel_id, scope) = canonical_scope(world, channel)?;
    let row = operator
        .root
        .read_runtime_scope_assignment(scope)
        .await
        .map_err(|error| Failure::Unavailable(format!("assignment: {error:?}")))?
        .ok_or_else(|| Failure::Rejected("scope has no assignment".into()))?;
    let node_identity = match (row.state, row.holder) {
        (AssignmentState::Assigned, Some(holder)) => {
            if let Some(offered) = &offered
                && !reporter.config.allows(&world_id, &channel_id, offered)
            {
                return Err(Failure::Rejected(
                    "node identity is not configured for the scope".into(),
                ));
            }
            bind_identity(operator, &holder, offered)?.ok_or(Failure::Usage(
                "no node identity is bound to the assigned node; pass --node-identity",
            ))?
        }
        (AssignmentState::Revoked, None) => {
            if offered.is_some() {
                return Err(Failure::Usage(
                    "a revocation carries no node identity (contract §16.1)",
                ));
            }
            let revocation = Revocation {
                assignment_epoch: reporter.config.assignment_epoch,
                world_id,
                channel_id,
                ownership_generation: row.ownership_generation,
                revoked_at: row.decided_at,
            };
            let started = std::time::Instant::now();
            let outcome = scope_assignment::report_revocation(
                &reporter.descriptor,
                &revocation,
                RetryPolicy::default(),
            )
            .await;
            event(&format!(
                "report=ReportScopeRevocationV1 world_id={} channel_id={} result={} attempts={} elapsed_ms={}",
                revocation.world_id,
                revocation.channel_id,
                result_class(outcome.result),
                outcome.attempts,
                started.elapsed().as_millis()
            ));
            return revocation_outcome(outcome.result, world, channel);
        }
        _ => return Err(Failure::Input("scope assignment row".into())),
    };
    if !reporter
        .config
        .allows(&world_id, &channel_id, &node_identity)
    {
        return Err(Failure::Rejected(
            "node identity is not configured for the scope".into(),
        ));
    }
    let assignment = Assignment {
        assignment_epoch: reporter.config.assignment_epoch,
        world_id,
        channel_id,
        ownership_generation: row.ownership_generation,
        node_identity,
        assigned_at: row.decided_at,
    };
    let started = std::time::Instant::now();
    let outcome =
        scope_assignment::report(&reporter.descriptor, &assignment, RetryPolicy::default()).await;
    let class = result_class(outcome.result);
    event(&format!(
        "report=ReportScopeAssignmentV1 world_id={} channel_id={} result={class} attempts={} elapsed_ms={}",
        assignment.world_id,
        assignment.channel_id,
        outcome.attempts,
        started.elapsed().as_millis()
    ));
    match outcome.result {
        Ok(_) => Ok(()),
        Err(not_delivered) if not_delivered.definite() => Err(Failure::Rejected(format!(
            "Platform refused the assignment report ({class}); the Game assignment stands"
        ))),
        Err(_) => Err(Failure::Ambiguous(format!(
            "assignment report not delivered ({class}); the Game assignment stands; \
             run `assignment report --world {world} --channel {channel}`"
        ))),
    }
}

fn result_class(result: Result<Delivery, NotDelivered>) -> &'static str {
    match result {
        Ok(delivery) => delivery.class(),
        Err(not_delivered) => not_delivered.class(),
    }
}

/// Exit outcome of a revocation report. Every failure, definite or not, names
/// the re-send command: the revocation stands and is reported again only by
/// `assignment report` (§16.1).
fn revocation_outcome(
    result: Result<Delivery, NotDelivered>,
    world: &str,
    channel: &str,
) -> Outcome {
    let class = result_class(result);
    let resend = format!("run `assignment report --world {world} --channel {channel}`");
    match result {
        Ok(_) => Ok(()),
        Err(not_delivered) if not_delivered.definite() => Err(Failure::Rejected(format!(
            "Platform refused the revocation report ({class}); the Game revocation stands; \
             {resend} once Platform accepts it"
        ))),
        Err(_) => Err(Failure::Ambiguous(format!(
            "revocation report not delivered ({class}); the Game revocation stands; {resend}"
        ))),
    }
}

async fn assignment(operator: &Operator, mut arguments: Arguments) -> Outcome {
    let action = arguments.words.get(1).cloned().unwrap_or_default();
    let reporter = reporter(
        oteryn_game_server::node::qualification_operator_uid().unwrap_or(0),
        operator.config.operator.service_uid,
        arguments.take_optional("report-config"),
        arguments.take_optional("node-config"),
        read_file,
    )?;
    let node_identity = arguments.take_optional("node-identity");
    if node_identity.is_some() && reporter.is_none() {
        return Err(Failure::Usage("--node-identity requires --report-config"));
    }
    if action == "report" {
        let world = arguments.take("world")?;
        let channel = arguments.take("channel")?;
        arguments.finish()?;
        let reporter =
            reporter.ok_or(Failure::Usage("assignment report requires --report-config"))?;
        return report(operator, &reporter, &world, &channel, node_identity).await;
    }
    let name = arguments.take("request")?;
    let writer = RuntimeScopeAssignmentWriter::open(operator.root.clone(), WRITER)
        .await
        .map_err(|error| Failure::Unavailable(format!("assignment writer: {error:?}")))?;
    if action == "reconcile" {
        if node_identity.is_some() {
            return Err(Failure::Usage(
                "--node-identity is not accepted by reconcile",
            ));
        }
        arguments.finish()?;
        let file = AssignmentRequestFile::decode(&operator.read_state(&name)?)
            .map_err(|_| Failure::Input("assignment request".into()))?;
        if file.instance_id.is_some() && reporter.is_some() {
            return Err(Failure::Usage(
                "Instance assignments have no Platform report",
            ));
        }
        let request = request_of(&file)?;
        return match writer
            .reconcile_with_channel_policy(&request, assignment_policy(&file)?)
            .await
        {
            Ok(ReconcileOutcome::Committed(receipt)) => {
                event(&format!(
                    "assignment=committed ownership_generation={} source_revision={}",
                    receipt.assignment.ownership_generation, receipt.assignment.source_revision
                ));
                report_committed(operator, reporter.as_ref(), &file).await
            }
            Ok(ReconcileOutcome::Absent) => {
                event("assignment=absent");
                Ok(())
            }
            Ok(ReconcileOutcome::Conflict) => Err(Failure::Rejected(
                "operation key committed another command".into(),
            )),
            Err(error) => Err(Failure::Ambiguous(format!("reconcile: {error:?}"))),
        };
    }
    // Any occupied writer slot must be reconciled before new work (D2).
    if let Some(key) = writer.unreconciled() {
        return Err(Failure::Ambiguous(format!(
            "operation {} is unreconciled; run `assignment reconcile` with its request file",
            hex(key.as_bytes())
        )));
    }
    let world = arguments.take("world")?;
    let channel = arguments.take_optional("channel");
    let instance = arguments.take_optional("instance");
    let scope = assignment_scope(&world, channel.as_deref(), instance.as_deref())?;
    if instance.is_some() && reporter.is_some() {
        return Err(Failure::Usage(
            "Instance assignments have no Platform report",
        ));
    }
    let (target_node_id, target_registration_revision) = match action.as_str() {
        "assign" | "replace" => {
            let node = arguments.take("node-id")?;
            decode_uuid("node-id", &node)?;
            (
                Some(node),
                Some(parse_u64("revision", &arguments.take("revision")?)?),
            )
        }
        "revoke" => (None, None),
        _ => {
            return Err(Failure::Usage(
                "assignment assign|replace|revoke|reconcile|report",
            ));
        }
    };
    let pvp_type = arguments.take_optional("pvp-type");
    let player_capacity = arguments
        .take_optional("player-capacity")
        .map(|value| {
            value.parse().map_err(|_| {
                Failure::Usage("--player-capacity requires an integer from 1 through 65535")
            })
        })
        .transpose()?;
    arguments.finish()?;
    // The reported node identity is validated before anything is written and
    // staged with the operation; it is bound to the target only on commit (§5).
    let staged = if let (Some(reporter), Some(_)) = (&reporter, &target_node_id) {
        let identity = node_identity.ok_or(Failure::Usage(
            "--report-config requires --node-identity for assign and replace",
        ))?;
        let (world_id, channel_id, _) = canonical_scope(
            &world,
            channel
                .as_deref()
                .ok_or(Failure::Usage("Platform report requires --channel"))?,
        )?;
        if !reporter.config.allows(&world_id, &channel_id, &identity) {
            return Err(Failure::Rejected(
                "node identity is not configured for the scope".into(),
            ));
        }
        Some(identity)
    } else if node_identity.is_some() && action == "revoke" {
        return Err(Failure::Usage(
            "--node-identity is refused for revoke: a revocation carries no node identity \
             (contract §16.1)",
        ));
    } else if node_identity.is_some() {
        return Err(Failure::Usage(
            "--node-identity is accepted by assign and replace",
        ));
    } else {
        None
    };
    let predecessor = if action == "assign" {
        None
    } else {
        Some(
            operator
                .root
                .read_runtime_scope_predecessor(scope)
                .await
                .map_err(|error| Failure::Unavailable(format!("predecessor: {error:?}")))?
                .ok_or_else(|| Failure::Rejected("scope has no assignment".into()))?,
        )
    };
    let file = AssignmentRequestFile {
        version: FILE_VERSION,
        operation_key: hex(
            &random_bytes::<32>().map_err(|_| Failure::Unavailable("randomness".into()))?
        ),
        actor: {
            operator.actor()?;
            operator.config.database.username.clone()
        },
        command: action,
        world_id: world,
        channel_id: channel,
        instance_id: instance,
        pvp_type,
        player_capacity,
        predecessor_generation: predecessor.map(|p| p.ownership_generation),
        predecessor_source_revision: predecessor.map(|p| p.source_revision),
        predecessor_guard_publication_revision: predecessor
            .and_then(|p| p.runtime_guard_publication_revision),
        target_node_id,
        target_registration_revision,
    };
    let request = request_of(&file)?;
    let policy = assignment_policy(&file)?;
    let bytes = file
        .encode()
        .map_err(|_| Failure::Input("assignment request".into()))?;
    if let (Some(identity), Some(holder)) = (&staged, target_holder(&file)?) {
        stage_identity(operator, &file.operation_key, &holder, identity)?;
    }
    operator.create_state(&name, None, &bytes)?;
    match writer.submit_with_channel_policy(&request, policy).await {
        Ok(AssignmentOutcome::Committed(receipt)) => {
            event(&format!(
                "assignment=committed ownership_generation={} source_revision={}",
                receipt.assignment.ownership_generation, receipt.assignment.source_revision
            ));
            report_committed(operator, reporter.as_ref(), &file).await
        }
        Ok(AssignmentOutcome::Rejected(rejection)) => Err(Failure::Rejected(format!(
            "assignment rejected: {rejection:?}"
        ))),
        Err(error) => Err(Failure::Ambiguous(format!(
            "assignment outcome unknown ({error:?}); run `assignment reconcile --request {name}`"
        ))),
    }
}

/// #935 activation issuer: `content activate --world <uuid> --channel <uuid> --sequence <n>
/// --previous empty|<n> --request <file>`. The digests and frame binding are computed from the
/// selected native room qualified for the World (`OTERYN_NATIVE_GAMEPLAY_MANIFEST`, if set).
/// An existing request file is replayed
/// exactly (its recorded issuance succeeds again; anything else rejects).
async fn content(operator: &Operator, mut arguments: Arguments) -> Outcome {
    if arguments.words.get(1).map(String::as_str) != Some("activate") {
        return Err(Failure::Usage("content activate"));
    }
    let name = arguments.take("request")?;
    let file = match operator.read_state_optional(&name)? {
        Some(bytes) => {
            arguments.finish()?;
            ContentActivationRequestFile::decode(&bytes)
                .map_err(|_| Failure::Input("content activation request".into()))?
        }
        None => {
            let world_text = arguments.take("world")?;
            let channel_text = arguments.take("channel")?;
            let sequence = parse_u64("sequence", &arguments.take("sequence")?)?;
            let previous = match arguments.take("previous")?.as_str() {
                "empty" => None,
                text => Some(parse_u64("previous", text)?),
            };
            arguments.finish()?;
            let world = WorldId::decode(&decode_uuid("world", &world_text)?)
                .map_err(|_| Failure::Input("world".into()))?;
            ChannelId::decode(&decode_uuid("channel", &channel_text)?)
                .map_err(|_| Failure::Input("channel".into()))?;
            if world_text == channel_text {
                return Err(Failure::Input("world and channel must differ".into()));
            }
            let room = match std::env::var_os("OTERYN_NATIVE_GAMEPLAY_MANIFEST") {
                Some(path) => qualify_native_entry_room_from_gameplay_manifest(
                    world,
                    std::path::Path::new(&path),
                ),
                None => qualify_native_entry_room(world),
            }
            .map_err(|error| Failure::Input(format!("native entry room: {error}")))?;
            let file = ContentActivationRequestFile {
                version: FILE_VERSION,
                world_id: world_text,
                channel_id: channel_text,
                activation_sequence: sequence,
                previous_sequence: previous,
                server_artifact_digest: hex(&room.compiled().server_digest()),
                client_artifact_digest: hex(&room.compiled().client_digest()),
                frame_binding_digest: hex(&room.frame_binding().digest()),
            };
            let bytes = file
                .encode()
                .map_err(|_| Failure::Input("content activation request".into()))?;
            operator.create_state(&name, None, &bytes)?;
            file
        }
    };
    let invalid = || Failure::Input("content activation request".into());
    let request = ContentActivationRequest {
        world_id: WorldId::decode(&decode_uuid("world", &file.world_id)?).map_err(|_| invalid())?,
        channel_id: ChannelId::decode(&decode_uuid("channel", &file.channel_id)?)
            .map_err(|_| invalid())?,
        activation_sequence: file.activation_sequence,
        previous_sequence: file.previous_sequence,
        server_artifact_digest: hex_bytes::<32>(&file.server_artifact_digest)
            .map_err(|_| invalid())?,
        client_artifact_digest: hex_bytes::<32>(&file.client_artifact_digest)
            .map_err(|_| invalid())?,
        frame_binding_digest: hex_bytes::<32>(&file.frame_binding_digest).map_err(|_| invalid())?,
    };
    match operator.root.record_content_activation(&request).await {
        Ok(true) => {
            event(&format!(
                "content_activation=recorded activation_sequence={} server_digest={} client_digest={} frame_binding={}",
                file.activation_sequence,
                file.server_artifact_digest,
                file.client_artifact_digest,
                file.frame_binding_digest
            ));
            Ok(())
        }
        Ok(false) => Err(Failure::Rejected(
            "content activation is not granted for this scope, stale, not newer or conflicts with the recorded sequence".into(),
        )),
        Err(error) => Err(Failure::Ambiguous(format!(
            "content activation outcome unknown ({error:?}); re-run with the same --request {name}"
        ))),
    }
}

const PROJECTION_USAGE: &str = "projection resync --raise-epoch true|false: re-enqueue every \
account for ListCharactersForAccount and print the projection epoch. `true` raises the epoch \
above the epoch fence and then persists the fence; it uses the [projection] operator \
credential of the ops config. After a Character store restore: stop the node (its publisher), \
restore, run `projection resync --raise-epoch true`, then start the node.";

/// `projection resync` (contract §5): prints only the epoch. It connects
/// only the projection login: a process holds one production root, so it
/// runs before, and instead of, the operator root.
async fn projection(
    config: &OpsConfig,
    mut arguments: Arguments,
    connect: impl AsyncFn(&DatabaseConfig) -> Result<DurabilityRoot, Failure>,
) -> Outcome {
    use oteryn_game_server::native_admission_source::account_characters::EpochFenceFile;
    use oteryn_game_server::node::serve::resync;
    if arguments.words.get(1).map(String::as_str) != Some("resync") || arguments.words.len() != 2 {
        return Err(Failure::Usage(PROJECTION_USAGE));
    }
    let raise = match arguments.take("raise-epoch")?.as_str() {
        "true" => true,
        "false" => false,
        _ => return Err(Failure::Usage(PROJECTION_USAGE)),
    };
    arguments.finish()?;
    let config = config.projection.as_ref().ok_or(Failure::Usage(
        "projection resync requires the [projection] section",
    ))?;
    let root = connect(&config.database).await?;
    let mut fence = EpochFenceFile::new(config.epoch_fence_file.clone());
    resync_outcome(resync(&root, raise, &mut fence).await)
}

const PUBLIC_PROJECTION_USAGE: &str = "public-projection resync --family \
all|highscores|character_profile|world_online|world_totals|character_deaths|guild|house|character_online_sessions|world_daily_kills|world_daily|character_skills|character_achievements|character_equipment|character_outfit --raise-epoch true|false: re-enqueue the current \
public snapshots of the family for the Platform public read model and print the public projection \
epoch. `true` (only with `--family all`) raises the epoch above the public epoch fence and then \
persists the fence; it uses the [public_projection] operator credential of the ops config. After a \
Character store restore: stop the node, restore, run `public-projection resync --family all \
--raise-epoch true`, then start the node.";

/// `public-projection resync` (PUBLIC-PROJ §5): prints only the epoch. Like
/// `projection resync`, it connects only its own login, before and instead
/// of the operator root.
async fn public_projection(
    config: &OpsConfig,
    mut arguments: Arguments,
    connect: impl AsyncFn(&DatabaseConfig) -> Result<DurabilityRoot, Failure>,
) -> Outcome {
    use oteryn_game_server::native_admission_source::account_characters::EpochFenceFile;
    use oteryn_game_server::node::serve::public_resync;
    if arguments.words.get(1).map(String::as_str) != Some("resync") || arguments.words.len() != 2 {
        return Err(Failure::Usage(PUBLIC_PROJECTION_USAGE));
    }
    let family = arguments.take("family")?;
    if ![
        "all",
        "highscores",
        "character_profile",
        "world_online",
        "world_totals",
        "character_deaths",
        "character_online_sessions",
        "world_daily_kills",
        "world_daily",
        "guild",
        "house",
        "character_skills",
        "character_achievements",
        "character_equipment",
        "character_outfit",
    ]
    .contains(&family.as_str())
    {
        return Err(Failure::Usage(PUBLIC_PROJECTION_USAGE));
    }
    let raise = match arguments.take("raise-epoch")?.as_str() {
        "true" if family == "all" => true,
        "false" => false,
        _ => return Err(Failure::Usage(PUBLIC_PROJECTION_USAGE)),
    };
    arguments.finish()?;
    let config = config.public_projection.as_ref().ok_or(Failure::Usage(
        "public-projection resync requires the [public_projection] section",
    ))?;
    let root = connect(&config.database).await?;
    let mut fence = EpochFenceFile::new(config.epoch_fence_file.clone());
    resync_outcome(public_resync(&root, &family, raise, &mut fence).await)
}

fn resync_outcome(result: Result<u64, oteryn_game_server::node::serve::ResyncError>) -> Outcome {
    use oteryn_game_server::node::serve::ResyncError;
    match result {
        Ok(epoch) => {
            println!("{epoch}");
            Ok(())
        }
        Err(error @ ResyncError::FenceInvalid) => Err(Failure::Input(error.to_string())),
        Err(
            error @ ResyncError::Durability(
                oteryn_game_server::durability::DurabilityError::CommitOutcomeUnknown,
            ),
        ) => Err(Failure::Ambiguous(error.to_string())),
        Err(error @ (ResyncError::HolderBusy(_) | ResyncError::Durability(_))) => {
            Err(Failure::Unavailable(error.to_string()))
        }
        Err(
            error @ (ResyncError::NotAboveFence { .. }
            | ResyncError::Unexpected
            | ResyncError::FenceUnwritten { .. }),
        ) => Err(Failure::Rejected(error.to_string())),
    }
}

fn check_operator_uid(invoking: u32, qualification_uid: Option<u32>) -> Outcome {
    if invoking != qualification_uid.unwrap_or(0) {
        return Err(Failure::Identity("oteryn-game-ops runs only as root"));
    }
    Ok(())
}

fn check_service_uid(invoking: u32, service_uid: u32, qualification_uid: Option<u32>) -> Outcome {
    #[cfg(not(feature = "qualification-unprivileged"))]
    let _ = qualification_uid;
    #[cfg(feature = "qualification-unprivileged")]
    if let Some(uid) = qualification_uid {
        if service_uid != uid {
            return Err(Failure::Identity(
                "unprivileged qualification requires operator and service to share a UID",
            ));
        }
        return Ok(());
    }
    if service_uid == invoking {
        return Err(Failure::Identity(
            "oteryn-game-ops refuses to run as the service user",
        ));
    }
    Ok(())
}

/// Export the owner-importable catalogue without using a database credential.
fn world_reset_house_catalogue(mut arguments: Arguments, uid: u32) -> Outcome {
    use oteryn_game_server::durability::world_reset::BundleHouseCatalogue;
    let bundle = PathBuf::from(arguments.take("bundle")?);
    let digest = arguments.take("digest")?;
    arguments.finish()?;
    let digest =
        hex_bytes::<32>(&digest).map_err(|_| Failure::Input("invalid bundle digest".into()))?;
    let bytes = read_file(
        "--bundle",
        &bundle,
        FileClass::Trusted,
        uid,
        oteryn_world_bundle::bundle::READ_CAPS.file_bytes,
    )?;
    let catalogue = BundleHouseCatalogue::decode(&bytes, digest)
        .map_err(|error| Failure::Input(error.to_string()))?;
    let json = serde_json::json!({"bundle_digest": hex(&digest), "house_tiles": catalogue.tiles()});
    serde_json::to_writer(std::io::stdout().lock(), &json)
        .map_err(|error| Failure::Unavailable(error.to_string()))?;
    println!();
    Ok(())
}

const WORLD_RESET_USAGE: &str = "world-reset cutover --node-config <path> --epoch <active epoch> \
--request <file>: end the active epoch of a World and move it to the release of that node \
configuration. world-reset initialize --node-config <path>: write epoch zero of a World without \
one. Both use the [projection] operator credential of the ops config and need every node of the \
World stopped. world-reset house-catalogue --bundle <path> --digest <digest>: export the Houses of \
a World bundle.";

/// `world-reset cutover` and `world-reset initialize` run as the schema owner, like
/// `projection resync`, and instead of the operator root.
async fn world_reset(
    config: OpsConfig,
    invoking: u32,
    mut arguments: Arguments,
    connect: impl AsyncFn(&DatabaseConfig) -> Result<DurabilityRoot, Failure>,
) -> Outcome {
    use oteryn_game_server::node::serve::world_cutover::WorldRelease;
    let cutover = match arguments.words.get(1).map(String::as_str) {
        Some("cutover") if arguments.words.len() == 2 => Some((
            parse_u64("epoch", &arguments.take("epoch")?)?,
            arguments.take("request")?,
        )),
        Some("initialize") if arguments.words.len() == 2 => None,
        _ => return Err(Failure::Usage(WORLD_RESET_USAGE)),
    };
    let node_path = arguments.take("node-config")?;
    arguments.finish()?;
    let database = config
        .projection
        .as_ref()
        .ok_or(Failure::Usage(
            "world-reset requires the [projection] section",
        ))?
        .database
        .clone();
    let service = config.operator.service_uid;
    let state = secure_file::open_state_directory(&config.operator.state_directory, invoking)
        .map_err(|error| Failure::Input(format!("operator.state_directory: {error:?}")))?;
    let node = node_config(service, &node_path)?;
    let release = WorldRelease::read(&node, |path| {
        Ok(read_file(
            "world_bundle.path",
            path,
            FileClass::Trusted,
            service,
            oteryn_world_bundle::bundle::READ_CAPS.file_bytes,
        )?)
    })
    .map_err(|error| Failure::Input(error.to_string()))?;
    let operator = Operator {
        root: connect(&database).await?,
        config,
        state,
    };
    match cutover {
        Some((epoch, request)) => world_cutover(&operator, &release, epoch, &request).await,
        None => world_initialize(&operator, &release).await,
    }
}

async fn world_initialize(
    operator: &Operator,
    release: &oteryn_game_server::node::serve::world_cutover::WorldRelease,
) -> Outcome {
    use oteryn_game_server::durability::DurabilityError;
    let content = release
        .content(false)
        .map_err(|error| Failure::Input(error.to_string()))?;
    match operator
        .root
        .initialize_world_epoch(release.world(), content)
        .await
    {
        Ok(Ok(created)) => {
            event(if created {
                "world_epoch=initialized reset_epoch=0"
            } else {
                "world_epoch=already_initialized reset_epoch=0"
            });
            Ok(())
        }
        Ok(Err(reason)) => Err(Failure::Rejected(reason)),
        Err(error @ DurabilityError::CommitOutcomeUnknown) => {
            Err(Failure::Ambiguous(error.to_string()))
        }
        Err(error) => Err(Failure::Unavailable(error.to_string())),
    }
}

async fn world_cutover(
    operator: &Operator,
    release: &oteryn_game_server::node::serve::world_cutover::WorldRelease,
    epoch: u64,
    request: &str,
) -> Outcome {
    use oteryn_game_server::durability::DurabilityError;
    use oteryn_game_server::durability::public_projections::RESYNC_DEADLINE;
    use oteryn_game_server::durability::world_reset::WorldCutoverOutcome;
    let input =
        |error: oteryn_game_server::node::serve::BootError| Failure::Input(error.to_string());
    let content = release.content(true).map_err(input)?;
    let file = WorldCutoverRequestFile {
        version: FILE_VERSION,
        world_id: uuid_text(release.world().as_bytes()),
        reset_epoch: epoch,
        world_bundle_digest: hex(&content.target),
        map_revision: content.map_revision.clone(),
        server_artifact_digest: hex(&content.server),
        client_artifact_digest: hex(&content.client),
        frame_binding_digest: hex(&content.frame),
    };
    let invalid = || Failure::Input(format!("retained World cutover request {request}"));
    match operator.read_state_optional(request)? {
        Some(bytes) => {
            let retained = WorldCutoverRequestFile::decode(&bytes).map_err(|_| invalid())?;
            if retained != file {
                return Err(Failure::Input(format!(
                    "the retained request {request} names another World cutover"
                )));
            }
        }
        None => {
            let bytes = file.encode().map_err(|_| invalid())?;
            operator.create_state(request, None, &bytes)?;
        }
    }
    let root = &operator.root;
    // Every node of the World is stopped; one transaction qualifies all its Houses.
    let _deadline = root.boot_pass_deadline(RESYNC_DEADLINE);
    let unavailable = |error: DurabilityError| Failure::Unavailable(error.to_string());
    let installed = root
        .installed_house_decorations(release.world())
        .await
        .map_err(unavailable)?;
    let cutover = release.cutover(epoch, content, &installed).map_err(input)?;
    root.maintain_ready_once().await.map_err(unavailable)?;
    match root.publish_world_cutover(release.world(), cutover).await {
        Ok(WorldCutoverOutcome::Published) => {
            event(&format!("world_cutover=published reset_epoch={epoch}"));
            Ok(())
        }
        Ok(WorldCutoverOutcome::AlreadyPublished) => {
            event(&format!(
                "world_cutover=already_published reset_epoch={epoch}"
            ));
            Ok(())
        }
        Ok(WorldCutoverOutcome::HouseConflicts(conflicts)) => {
            for (house, reason) in &conflicts {
                event(&format!(
                    "world_cutover=house_conflict house={house} reason=\"{reason}\""
                ));
            }
            Err(Failure::Rejected(format!(
                "{} House conflicts; nothing was written",
                conflicts.len()
            )))
        }
        Ok(WorldCutoverOutcome::Refused(reason)) => Err(Failure::Rejected(reason)),
        Err(DurabilityError::CommitOutcomeUnknown) => Err(Failure::Ambiguous(format!(
            "World cutover outcome unknown; re-run with the same --request {request}"
        ))),
        Err(error) => Err(unavailable(error)),
    }
}

async fn run(raw: Vec<String>) -> Outcome {
    let mut arguments = Arguments::parse(raw)?;
    let invoking = secure_file::effective_uid();
    let qualification_uid = oteryn_game_server::node::qualification_operator_uid();
    if arguments.words == ["world-reset", "house-catalogue"] {
        check_operator_uid(invoking, qualification_uid)?;
        return world_reset_house_catalogue(arguments, invoking);
    }
    let config_path = PathBuf::from(arguments.take("config")?);
    check_operator_uid(invoking, qualification_uid)?;
    let document = read_file(
        "--config",
        &config_path,
        FileClass::Trusted,
        invoking,
        oteryn_game_server::node::config::MAX_CONFIG_BYTES,
    )?;
    let config = OpsConfig::parse(&document).map_err(|error| Failure::Input(error.to_string()))?;
    check_service_uid(invoking, config.operator.service_uid, qualification_uid)?;
    dispatch(
        config,
        invoking,
        arguments,
        async |database: &DatabaseConfig| Ok(connect_root(database, invoking).await?),
    )
    .await
}

async fn dispatch(
    config: OpsConfig,
    invoking: u32,
    arguments: Arguments,
    connect: impl AsyncFn(&DatabaseConfig) -> Result<DurabilityRoot, Failure>,
) -> Outcome {
    if arguments.words.first().map(String::as_str) == Some("offline") {
        return offline::dispatch(&config, invoking, arguments).await;
    }
    if arguments.words.first().map(String::as_str) == Some("offline-executor") {
        return offline::worker::serve(&config, invoking, arguments).await;
    }
    if arguments.words.first().map(String::as_str) == Some("projection") {
        return projection(&config, arguments, connect).await;
    }
    if arguments.words.first().map(String::as_str) == Some("public-projection") {
        return public_projection(&config, arguments, connect).await;
    }
    if arguments.words.first().map(String::as_str) == Some("world-reset") {
        return world_reset(config, invoking, arguments, connect).await;
    }
    if arguments.words == ["character", "restore-services"] {
        return restore_services(&config, arguments, connect).await;
    }
    let state = secure_file::open_state_directory(&config.operator.state_directory, invoking)
        .map_err(|error| Failure::Input(format!("operator.state_directory: {error:?}")))?;
    let root = connect(&config.database).await?;
    let operator = Operator {
        config,
        state,
        root,
    };
    match arguments.words.first().map(String::as_str) {
        Some("authorization") => authorization(&operator, arguments).await,
        Some("registration") => registration(&operator, arguments).await,
        Some("s2") => s2(&operator, arguments).await,
        Some("character") => character(&operator, arguments).await,
        Some("assignment") => assignment(&operator, arguments).await,
        Some("content") => content(&operator, arguments).await,
        _ => Err(Failure::Usage(
            "oteryn-game-ops --config <path> assignment|authorization|character|content|offline|projection|public-projection|registration|s2|world-reset ...",
        )),
    }
}

fn main() -> ExitCode {
    const PROCESS: &str = "oteryn-game-ops";
    let version = env!("CARGO_PKG_VERSION");
    if oteryn_game_server::node::serve::begin_process(
        PROCESS,
        version,
        FailureKind::LogSpecInvalid.code(),
    )
    .is_err()
    {
        return ExitCode::from(2);
    }
    let raw: Vec<String> = std::env::args().skip(1).collect();
    if raw.first().map(String::as_str) == Some("--version") {
        println!("{PROCESS} {}", oteryn_error_codes::build_id(version));
        return ExitCode::SUCCESS;
    }
    let mut startup = oteryn_error_codes::Span::start(
        oteryn_error_codes::Level::Info,
        "node",
        "startup_stage",
        None,
    );
    startup.field("stage", "ops_runtime");
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => {
            startup.set_outcome("ok");
            runtime
        }
        Err(_) => {
            startup.set_outcome("failed");
            startup.set_code(FailureKind::Unavailable.code());
            return ExitCode::from(5);
        }
    };
    drop(startup);
    let command = raw
        .iter()
        .find_map(|word| match word.as_str() {
            "assignment" | "authorization" | "character" | "content" | "offline"
            | "offline-executor" | "projection" | "public-projection" | "registration" | "s2"
            | "world-reset" => Some(word.as_str()),
            _ => None,
        })
        .unwrap_or("unknown");
    let mut span = oteryn_error_codes::Span::start(
        oteryn_error_codes::Level::Info,
        "ops",
        "ops_command",
        None,
    );
    span.field("command", command);
    match runtime.block_on(run(raw)) {
        Ok(()) => {
            span.set_outcome("ok");
            ExitCode::SUCCESS
        }
        Err(failure) => {
            span.set_outcome("failed");
            span.set_code(failure.kind().code());
            let detail = failure.to_string();
            let line =
                oteryn_error_codes::Line::new(oteryn_error_codes::Level::Error, "ops", "failed")
                    .code(failure.kind().code())
                    .detail(&detail);
            oteryn_game_server::node::serve::emit(PROCESS, &line);
            ExitCode::from(failure.code())
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn scope_assignment_reporter_refuses_locator_key_reuse()
    -> Result<(), Box<dyn std::error::Error>> {
        scope_report_with_locator(
            LocatorCertificate::Matching,
            true,
            LocatorKey::SeparateFile,
            false,
        )
    }

    #[test]
    fn recovery_locator_certificate_refuses_assignment_key_reuse_without_locator_key()
    -> Result<(), Box<dyn std::error::Error>> {
        scope_report_with_locator(
            LocatorCertificate::Matching,
            true,
            LocatorKey::Missing,
            false,
        )
    }

    #[test]
    fn recovery_locator_missing_cert_keeps_assignment_reporting()
    -> Result<(), Box<dyn std::error::Error>> {
        scope_report_with_locator(
            LocatorCertificate::Missing,
            false,
            LocatorKey::Missing,
            false,
        )
    }

    #[test]
    fn recovery_locator_malformed_cert_keeps_assignment_reporting()
    -> Result<(), Box<dyn std::error::Error>> {
        scope_report_with_locator(
            LocatorCertificate::InvalidDer,
            false,
            LocatorKey::SeparateFile,
            false,
        )
    }

    #[test]
    fn recovery_locator_missing_cert_refuses_assignment_key_reuse()
    -> Result<(), Box<dyn std::error::Error>> {
        scope_report_with_locator(
            LocatorCertificate::Missing,
            true,
            LocatorKey::SeparateFile,
            false,
        )
    }

    #[test]
    fn recovery_locator_malformed_cert_refuses_assignment_key_reuse()
    -> Result<(), Box<dyn std::error::Error>> {
        scope_report_with_locator(
            LocatorCertificate::InvalidDer,
            true,
            LocatorKey::SeparateFile,
            false,
        )
    }

    #[test]
    fn recovery_locator_stale_cert_refuses_assignment_key_reuse()
    -> Result<(), Box<dyn std::error::Error>> {
        scope_report_with_locator(
            LocatorCertificate::Stale,
            true,
            LocatorKey::SeparateFile,
            false,
        )
    }

    #[test]
    fn recovery_locator_malformed_spki_refuses_assignment_key_reuse()
    -> Result<(), Box<dyn std::error::Error>> {
        scope_report_with_locator(
            LocatorCertificate::MalformedSpki,
            true,
            LocatorKey::SeparateFile,
            false,
        )
    }

    #[test]
    fn recovery_locator_shared_key_path_with_missing_cert_is_rejected()
    -> Result<(), Box<dyn std::error::Error>> {
        scope_report_with_locator(
            LocatorCertificate::Missing,
            true,
            LocatorKey::SharedPath,
            false,
        )
    }

    #[test]
    fn recovery_locator_shared_key_path_with_stale_cert_is_rejected()
    -> Result<(), Box<dyn std::error::Error>> {
        scope_report_with_locator(
            LocatorCertificate::Stale,
            true,
            LocatorKey::SharedPath,
            false,
        )
    }

    #[test]
    fn recovery_locator_public_certificate_copy_keeps_reporting()
    -> Result<(), Box<dyn std::error::Error>> {
        scope_report_with_locator(
            LocatorCertificate::Matching,
            false,
            LocatorKey::SeparateFile,
            true,
        )
    }

    #[test]
    fn recovery_locator_refuses_public_peer_with_same_key_and_different_subject()
    -> Result<(), Box<dyn std::error::Error>> {
        scope_report_with_locator(
            LocatorCertificate::ForeignPublicPeer,
            false,
            LocatorKey::SeparateFile,
            true,
        )
    }

    #[test]
    fn recovery_locator_public_copy_stays_exempt_during_key_rotation()
    -> Result<(), Box<dyn std::error::Error>> {
        scope_report_with_locator(
            LocatorCertificate::Matching,
            false,
            LocatorKey::Rotated,
            true,
        )
    }

    #[test]
    fn recovery_locator_public_certificate_copy_is_allowed_only_with_separate_assignment_key()
    -> Result<(), Box<dyn std::error::Error>> {
        scope_report_with_locator(
            LocatorCertificate::Matching,
            true,
            LocatorKey::Missing,
            true,
        )?;
        scope_report_with_locator(LocatorCertificate::Missing, true, LocatorKey::Missing, true)?;
        scope_report_with_locator(
            LocatorCertificate::Matching,
            false,
            LocatorKey::Missing,
            true,
        )
    }

    #[test]
    fn g1loc_ops_refuses_hard_linked_authority_key() -> Result<(), Box<dyn std::error::Error>> {
        scope_report_with_locator(
            LocatorCertificate::Missing,
            true,
            LocatorKey::HardLink,
            false,
        )
    }

    #[test]
    fn g1loc_ops_refuses_authority_certificate_path() -> Result<(), Box<dyn std::error::Error>> {
        scope_report_with_locator(
            LocatorCertificate::Authority,
            true,
            LocatorKey::Missing,
            false,
        )
    }

    #[test]
    fn g1loc_ops_refuses_hard_linked_authority_certificate()
    -> Result<(), Box<dyn std::error::Error>> {
        scope_report_with_locator(
            LocatorCertificate::AuthorityLink,
            true,
            LocatorKey::Missing,
            false,
        )
    }

    #[test]
    fn g1loc_ops_checks_key_with_relative_certificate_path()
    -> Result<(), Box<dyn std::error::Error>> {
        scope_report_with_locator(
            LocatorCertificate::RelativeField,
            true,
            LocatorKey::SeparateFile,
            false,
        )
    }

    #[test]
    fn g1loc_ops_refuses_same_key_public_certificate_without_node_certificate()
    -> Result<(), Box<dyn std::error::Error>> {
        scope_report_with_locator(
            LocatorCertificate::Missing,
            false,
            LocatorKey::SeparateFile,
            true,
        )
    }

    #[test]
    fn g1loc_ops_refuses_different_der_public_certificate_after_renewal()
    -> Result<(), Box<dyn std::error::Error>> {
        scope_report_with_locator(
            LocatorCertificate::Renewed,
            false,
            LocatorKey::SeparateFile,
            true,
        )
    }

    #[test]
    fn g1loc_ops_checks_key_without_certificate_field() -> Result<(), Box<dyn std::error::Error>> {
        scope_report_with_locator(
            LocatorCertificate::NoField,
            true,
            LocatorKey::SeparateFile,
            false,
        )
    }

    #[derive(PartialEq, Eq)]
    enum LocatorKey {
        SharedPath,
        HardLink,
        SeparateFile,
        Rotated,
        Missing,
    }

    enum LocatorCertificate {
        Matching,
        ForeignPublicPeer,
        Authority,
        AuthorityLink,
        RelativeField,
        Renewed,
        NoField,
        Missing,
        InvalidDer,
        Stale,
        MalformedSpki,
    }

    fn scope_report_with_locator(
        certificate: LocatorCertificate,
        shared_key: bool,
        locator_key_file: LocatorKey,
        public_copy: bool,
    ) -> Result<(), Box<dyn std::error::Error>> {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::Builder::new()
            .prefix("scope-report-locator-")
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in(env!("CARGO_MANIFEST_DIR"))?;
        let dir = directory.path();
        let pem = |label, der: &[u8]| {
            use base64::Engine as _;
            let encoded = base64::engine::general_purpose::STANDARD.encode(der);
            format!("-----BEGIN {label}-----\n{encoded}\n-----END {label}-----\n")
        };
        let path = dir.display();
        let issue = |name: &str| {
            let key = rcgen::KeyPair::generate()?;
            let mut params = rcgen::CertificateParams::new(vec![name.into()])?;
            params.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ClientAuth];
            Ok::<_, rcgen::Error>((params.self_signed(&key)?, key))
        };
        let (evidence, _) = issue("evidence.test")?;
        let (status, _) = issue("status.test")?;
        let (locator, locator_key) = issue("locator.test")?;
        for (name, cert) in [
            ("evidence", &evidence),
            ("status", &status),
            ("status-public", &status),
            ("locator", &locator),
        ] {
            let file = dir.join(format!("{name}.pem"));
            std::fs::write(&file, pem("CERTIFICATE", cert.der().as_ref()))?;
            std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o600))?;
        }
        let locator_key_name = if locator_key_file == LocatorKey::SharedPath {
            "assignment.key"
        } else {
            "locator.key"
        };
        let node = format!(
            r#"
[listener]
address = "127.0.0.1:7171"
entry_deadline_ms = 20000
max_connections = 256
max_handshake_units = 64
certificate_chain_file = "{path}/gameplay.crt"
private_key_file = "{path}/gameplay.key"
[scope]
world_id = "01890f4c-3b2a-7c01-8d11-9a321b7c0002"
channel_id = "01890f4c-3b2a-7c01-8d11-9a321b7c0003"
assignment_wait_ms = 600000
preproduction_actor_capacity = 131072
[database]
transport_ip = "127.0.0.1"
port = 5432
tls_server_name = "db.internal"
database = "oteryn"
username = "node_login"
password_file = "{path}/pg-password"
root_ca_file = "{path}/db-ca.pem"
holder_slot = 0
[character]
fence_directory = "{path}/character-fence"
authority_scope_id = "character-primary"
issuer_identity = "game-ops"
[control]
socket_path = "{path}/control.sock"
[readiness]
source_authority = "oteryn:runtime:world-1:channel-1"
route_revision = "route-1"
runtime_observation_revision = "observation-1"
ruleset_revision = "ruleset-1"
content_revision = "content-1"
map_revision = "map-1"
world_policy_revision = "policy-1"
required_gameplay_capabilities = []
offer_revision = "offer-1"
[platform]
source_authority = "platform"
endpoint = "127.0.0.1:8443"
peer_name = "source.test"
trust_roots_file = "{path}/evidence.pem"
client_certificate_file = "{path}/evidence.pem"
client_key_file = "{path}/evidence.key"
descriptor_revision = 1
installed_at = 1
[platform.runtime_status]
client_certificate_file = "{path}/status.pem"
client_key_file = "{path}/status.key"
assignment_epoch = 1
[platform.recovery_locator]
client_certificate_file = "{path}/locator.pem"
client_key_file = "{path}/{locator_key_name}"
[launch]
authorization_file = "{path}/launch.json"
s2_authorization_file = "{path}/s2.json"
"#
        );
        let node_path = dir.join("node.toml");
        let node = match certificate {
            LocatorCertificate::NoField => node.replace(
                &format!("client_certificate_file = \"{path}/locator.pem\"\n"),
                "",
            ),
            LocatorCertificate::Authority => node.replace("/locator.pem", "/assignment.pem"),
            LocatorCertificate::RelativeField => {
                node.replace(&format!("{path}/locator.pem"), "locator.pem")
            }
            _ => node,
        };
        std::fs::write(&node_path, node)?;
        let locator_cert_path = dir.join("locator.pem");
        match certificate {
            LocatorCertificate::Matching
            | LocatorCertificate::ForeignPublicPeer
            | LocatorCertificate::Authority
            | LocatorCertificate::RelativeField
            | LocatorCertificate::NoField => {}
            LocatorCertificate::AuthorityLink => std::fs::remove_file(locator_cert_path)?,
            LocatorCertificate::Renewed => {
                let mut params = rcgen::CertificateParams::new(vec!["locator.test".into()])?;
                params.serial_number = Some(2_u64.into());
                params.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ClientAuth];
                let renewed = params.self_signed(&locator_key)?;
                assert_ne!(renewed.der(), locator.der());
                std::fs::write(
                    locator_cert_path,
                    pem("CERTIFICATE", renewed.der().as_ref()),
                )?;
            }
            LocatorCertificate::Missing => std::fs::remove_file(locator_cert_path)?,
            LocatorCertificate::InvalidDer => {
                std::fs::write(locator_cert_path, pem("CERTIFICATE", b"invalid DER"))?;
            }
            LocatorCertificate::Stale => {
                let (stale, _) = issue("locator.test")?;
                rustls::server::ParsedCertificate::try_from(stale.der())?;
                std::fs::write(locator_cert_path, pem("CERTIFICATE", stale.der().as_ref()))?;
            }
            LocatorCertificate::MalformedSpki => {
                let mut der = locator.der().to_vec();
                let spki = rustls::server::ParsedCertificate::try_from(locator.der())?
                    .subject_public_key_info();
                let offset = der
                    .windows(spki.as_ref().len())
                    .position(|bytes| bytes == spki.as_ref())
                    .ok_or("missing SPKI in fixture")?;
                // Change the P-256 SPKI's AlgorithmIdentifier SEQUENCE tag.
                assert_eq!(der[offset + 2], 0x30);
                der[offset + 2] = 0x04;
                let leaf = CertificateDer::from(der.as_slice());
                rustls::server::ParsedCertificate::try_from(&leaf)?;
                std::fs::write(locator_cert_path, pem("CERTIFICATE", &der))?;
            }
        }
        let write_key = |name, key: &rcgen::KeyPair| -> std::io::Result<_> {
            let path = dir.join(name);
            std::fs::write(&path, pem("PRIVATE KEY", &key.serialize_der()))?;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
            Ok(path)
        };
        if locator_key_file == LocatorKey::SeparateFile {
            write_key("locator.key", &locator_key)?;
        } else if locator_key_file == LocatorKey::Rotated {
            write_key("locator.key", &rcgen::KeyPair::generate()?)?;
        }
        let public_leaf = if matches!(certificate, LocatorCertificate::ForeignPublicPeer) {
            let mut params = rcgen::CertificateParams::new(vec!["other-producer.test".into()])?;
            params
                .distinguished_name
                .push(rcgen::DnType::CommonName, "other-producer.test");
            params.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ClientAuth];
            params.self_signed(&locator_key)?
        } else {
            locator
        };
        let report_key = if shared_key {
            locator_key
        } else {
            rcgen::KeyPair::generate()?
        };
        let report_key_file = write_key("assignment.key", &report_key)?;
        if locator_key_file == LocatorKey::HardLink {
            std::fs::hard_link(&report_key_file, dir.join("locator.key"))?;
        }
        let mut report = rcgen::CertificateParams::new(vec!["assignment.test".into()])?;
        report.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ClientAuth];
        let report = report.self_signed(&report_key)?;
        std::fs::write(
            dir.join("assignment.pem"),
            pem("CERTIFICATE", report.der().as_ref()),
        )?;
        if matches!(certificate, LocatorCertificate::AuthorityLink) {
            std::fs::hard_link(dir.join("assignment.pem"), dir.join("locator.pem"))?;
        }
        let public_certificates = if public_copy {
            let copy = dir.join("locator-public.pem");
            std::fs::write(&copy, pem("CERTIFICATE", public_leaf.der().as_ref()))?;
            std::fs::set_permissions(&copy, std::fs::Permissions::from_mode(0o644))?;
            format!(r#"["{}"]"#, copy.display())
        } else {
            "[]".into()
        };
        let report_path = dir.join("report.toml");
        std::fs::write(
            &report_path,
            format!(
                r#"
endpoint = "127.0.0.1:8443"
peer_name = "source.test"
trust_roots_file = "{path}/evidence.pem"
client_certificate_file = "{path}/assignment.pem"
client_key_file = "{path}/assignment.key"
assignment_epoch = 1
other_producer_certificate_files = {public_certificates}
[node_certificate_files]
"status.test" = "{path}/status-public.pem"
[[scope]]
world_id = "01890f4c-3b2a-7c01-8d11-9a321b7c0002"
channel_id = "01890f4c-3b2a-7c01-8d11-9a321b7c0003"
node_identities = ["status.test"]
"#
            ),
        )?;
        let owner = secure_file::effective_uid();
        let service = if matches!(
            locator_key_file,
            LocatorKey::SharedPath | LocatorKey::HardLink
        ) || matches!(
            certificate,
            LocatorCertificate::Authority | LocatorCertificate::AuthorityLink
        ) {
            owner ^ 1
        } else {
            owner
        };
        let result = reporter(
            owner,
            service,
            Some(report_path.display().to_string()),
            Some(node_path.display().to_string()),
            |field, path, class, uid, max| {
                // The test process owns the fixture files for both UIDs.
                // Keep the real ownership check when service reads the operator key.
                let fixture_owner = if path == report_key_file
                    || (locator_key_file == LocatorKey::HardLink && path == dir.join("locator.key"))
                    || (matches!(certificate, LocatorCertificate::Authority)
                        && path == dir.join("assignment.pem"))
                    || (matches!(certificate, LocatorCertificate::AuthorityLink)
                        && path == dir.join("locator.pem"))
                {
                    uid
                } else {
                    owner
                };
                read_file(field, path, class, fixture_owner, max)
            },
        );
        let conflicting_public_peer = public_copy
            && matches!(
                certificate,
                LocatorCertificate::Missing
                    | LocatorCertificate::Renewed
                    | LocatorCertificate::ForeignPublicPeer
            )
            && locator_key_file == LocatorKey::SeparateFile;
        if !shared_key && !conflicting_public_peer {
            assert!(
                matches!(result, Ok(Some(_))),
                "scope reporting uses its own certificate: {:?}",
                result.err()
            );
        } else {
            assert!(
                matches!(&result, Err(Failure::Input(detail)) if detail == "--report-config client identity"),
                "alternate certificate with the locator key must be rejected: {:?}",
                result.err()
            );
        }
        Ok(())
    }

    #[test]
    fn unprivileged_qualification_operator_requires_feature_and_setting() {
        use oteryn_game_server::node::qualification_operator_uid_for_setting;
        use std::ffi::OsStr;

        let current = 1000;
        for setting in [None, Some(OsStr::new("0")), Some(OsStr::new("1"))] {
            let enabled =
                cfg!(feature = "qualification-unprivileged") && setting == Some(OsStr::new("1"));
            let operator = qualification_operator_uid_for_setting(current, setting);
            assert_eq!(operator.unwrap_or(0), if enabled { current } else { 0 });
            if enabled {
                assert!(check_operator_uid(current, operator).is_ok());
                assert!(check_service_uid(current, current, operator).is_ok());
                assert!(matches!(
                    check_service_uid(current, current + 1, operator),
                    Err(Failure::Identity(
                        "unprivileged qualification requires operator and service to share a UID"
                    ))
                ));
            } else {
                assert!(check_operator_uid(0, operator).is_ok());
                assert!(check_service_uid(0, current, operator).is_ok());
                assert!(matches!(
                    check_operator_uid(current, operator),
                    Err(Failure::Identity("oteryn-game-ops runs only as root"))
                ));
                assert!(matches!(
                    check_service_uid(0, 0, operator),
                    Err(Failure::Identity(
                        "oteryn-game-ops refuses to run as the service user"
                    ))
                ));
            }
        }
    }

    #[test]
    fn retained_s2_unicode_descriptor_facts_return_input_error() {
        for facts in ["€a", "a€", "é", "😀", "00€a"] {
            let bytes = serde_json::to_vec(&serde_json::json!({
                "version": 1,
                "namespace": "namespace",
                "authorization": "authorization",
                "source_authority": "source",
                "initialized_at": 1,
                "descriptor_revision": 1,
                "installed_at": 1,
                "descriptor_facts": facts,
            }))
            .unwrap();
            let file = S2AuthorizationFile::decode(&bytes).unwrap();
            assert!(matches!(
                decode_facts(&file.descriptor_facts),
                Err(Failure::Input(detail)) if detail == "descriptor facts"
            ));
        }
    }

    #[test]
    fn descriptor_facts_keep_hexadecimal_validation_and_bounds() {
        assert_eq!(decode_facts("").unwrap(), Vec::<u8>::new());
        assert_eq!(decode_facts("000f80ff").unwrap(), [0, 15, 128, 255]);
        assert_eq!(decode_facts(&"ff".repeat(4096)).unwrap(), vec![255; 4096]);
        for facts in ["0", "gg", "FF", &"00".repeat(4097)] {
            assert!(matches!(decode_facts(facts), Err(Failure::Input(_))));
        }
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn ops_codes_match_the_registry() {
        let registry: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../docs/contracts/OTERYN_GAME_ERROR_CODE_REGISTRY.json"
        ))
        .expect("game registry");
        for kind in FailureKind::ALL {
            let code = kind.code();
            let entry = registry["codes"]
                .as_array()
                .expect("codes")
                .iter()
                .find(|entry| entry["code"].as_u64() == Some(u64::from(code.number)))
                .expect("registered");
            assert_eq!(entry["name"], code.name);
            assert_eq!(entry["category"], code.category().as_str());
            assert_eq!(entry["progression"], code.progression().as_str());
        }
    }

    #[test]
    fn failures_keep_their_exit_status_and_carry_their_own_code() {
        let cases = [
            (Failure::Usage("x"), 2, 6001),
            (Failure::Input(String::new()), 3, 6002),
            (Failure::Identity("x"), 4, 6003),
            (Failure::Unavailable(String::new()), 5, 6004),
            (Failure::Rejected(String::new()), 6, 6005),
            (Failure::Ambiguous(String::new()), 7, 6006),
        ];
        for (failure, exit, number) in cases {
            assert_eq!(failure.code(), exit);
            assert_eq!(failure.kind().code().number, number);
        }
    }
    #[test]
    fn a_world_without_a_creation_vocation_starts_on_the_newhaven_islet() {
        let world = |start_x, start_floor| WorldBundleConfig {
            path: "/bundle".into(),
            digest: "0".repeat(64),
            project_format_version: "1".into(),
            world_schema_version: "1".into(),
            content_revision: "content-1".into(),
            production: false,
            start_x,
            start_y: 32513,
            start_floor,
        };
        assert!(starts_on_the_newhaven_islet(Some(&world(32534, 7))));
        assert!(starts_on_the_newhaven_islet(Some(&world(32534, -7))));
        assert!(!starts_on_the_newhaven_islet(Some(&world(32534, 6))));
        assert!(!starts_on_the_newhaven_islet(Some(&world(32369, 7))));
        assert!(!starts_on_the_newhaven_islet(None));
    }

    #[test]
    fn active_interpretation_prints_the_line_the_deploy_wrapper_parses() -> Result<(), String> {
        assert_eq!(
            active_interpretation_line(None),
            "character_interpretation=none"
        );
        let active = CharacterInterpretationV1::new("profile.1", "rules:1", "content_1", "s-1")
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(
            active_interpretation_line(Some(&(7, active))),
            "character_interpretation=active revision=7 profile=profile.1 \
             ruleset=rules:1 content=content_1 starter=s-1"
        );
        Ok(())
    }

    #[test]
    fn projection_resync_connects_only_the_projection_login() {
        let database = |username: &str, password: &str| {
            format!(
                "transport_ip = \"127.0.0.1\"\nport = 5432\ntls_server_name = \"db.internal\"\n\
                 database = \"oteryn\"\nusername = \"{username}\"\n\
                 password_file = \"/etc/oteryn/ops/{password}\"\n\
                 root_ca_file = \"/etc/oteryn/ops/db-ca.pem\"\nholder_slot = 1\n"
            )
        };
        let document = format!(
            "[operator]\nstate_directory = \"/nonexistent/oteryn-ops-state\"\nservice_uid = 990\n\
             [database]\n{}\
             [character]\nfence_directory = \"/var/lib/oteryn/character-fence\"\n\
             authority_scope_id = \"character-primary\"\nissuer_identity = \"game-ops\"\n\
             [projection]\nepoch_fence_file = \"/var/lib/oteryn/projection/epoch-fence\"\n\
             [projection.database]\n{}",
            database("control_login", "pg-password"),
            database("projection_owner", "projection-pg-password"),
        );
        let config = OpsConfig::parse(document.as_bytes()).unwrap();
        let block_on = |future| {
            tokio::runtime::Builder::new_current_thread()
                .build()
                .unwrap()
                .block_on(future)
        };
        let connected = RefCell::new(Vec::new());
        let connect = async |database: &DatabaseConfig| {
            connected.borrow_mut().push(database.username.clone());
            Err(Failure::Unavailable("not connected in tests".into()))
        };
        let words = |words: &[&str]| {
            Arguments::parse(words.iter().map(|word| (*word).to_owned()).collect()).unwrap()
        };
        // Resync opens only the projection root: no operator root and no state.
        let resync = words(&["projection", "resync", "--raise-epoch", "true"]);
        let outcome = block_on(dispatch(config.clone(), 0, resync, &connect));
        assert!(matches!(outcome, Err(Failure::Unavailable(_))));
        assert_eq!(*connected.borrow(), ["projection_owner"]);
        // Every other command needs its state directory before the operator root.
        connected.borrow_mut().clear();
        let public = words(&[
            "public-projection",
            "resync",
            "--family",
            "all",
            "--raise-epoch",
            "true",
        ]);
        let outcome = block_on(dispatch(config.clone(), 0, public, &connect));
        assert!(
            matches!(outcome, Err(Failure::Usage(text)) if text.contains("[public_projection]"))
        );
        assert!(connected.borrow().is_empty());
        let other = words(&["content", "activate"]);
        let outcome = block_on(dispatch(config, 0, other, &connect));
        assert!(matches!(outcome, Err(Failure::Input(_))));
        assert!(connected.borrow().is_empty());
    }

    #[test]
    fn world_reset_refuses_wrong_arguments_before_any_login() {
        let document = |projection: &str| {
            format!(
                "[operator]\nstate_directory = \"/nonexistent/oteryn-ops-state\"\nservice_uid = 990\n\
                 [database]\n{WORLD_RESET_DATABASE}\
                 [character]\nfence_directory = \"/var/lib/oteryn/character-fence\"\n\
                 authority_scope_id = \"character-primary\"\nissuer_identity = \"game-ops\"\n{projection}"
            )
        };
        let owner = format!(
            "[projection]\nepoch_fence_file = \"/var/lib/oteryn/projection/epoch-fence\"\n\
             [projection.database]\n{WORLD_RESET_DATABASE}"
        );
        let connected = RefCell::new(0);
        let connect = async |_: &DatabaseConfig| {
            *connected.borrow_mut() += 1;
            Err(Failure::Unavailable("not connected in tests".into()))
        };
        let run = |projection: &str, words: &[&str]| {
            let config = OpsConfig::parse(document(projection).as_bytes()).unwrap();
            let arguments =
                Arguments::parse(words.iter().map(|word| (*word).to_owned()).collect()).unwrap();
            tokio::runtime::Builder::new_current_thread()
                .build()
                .unwrap()
                .block_on(dispatch(config, 0, arguments, &connect))
        };
        let node = ["--node-config", "/etc/oteryn/node.toml"];
        let cutover =
            |tail: &[&'static str]| [&["world-reset", "cutover"][..], &node[..], tail].concat();
        let whole = cutover(&["--epoch", "3", "--request", "cutover-3"]);
        for words in [
            vec!["world-reset"],
            vec!["world-reset", "publish"],
            [&["world-reset", "initialize", "now"][..], &node[..]].concat(),
            vec!["world-reset", "initialize"],
            [
                &["world-reset", "initialize"][..],
                &node[..],
                &["--epoch", "3"],
            ]
            .concat(),
            cutover(&["--epoch", "3"]),
            cutover(&["--request", "cutover-3"]),
            cutover(&["--epoch", "3", "--request", "cutover-3", "--force", "true"]),
        ] {
            let outcome = run(&owner, &words);
            assert!(matches!(outcome, Err(Failure::Usage(_))), "{words:?}");
        }
        let outcome = run(
            &owner,
            &cutover(&["--epoch", "next", "--request", "cutover-3"]),
        );
        assert!(matches!(outcome, Err(Failure::Input(text)) if text == "invalid epoch"));
        // The control login of the ops config cannot publish a reset.
        let outcome = run("", &whole);
        assert!(matches!(outcome, Err(Failure::Usage(text)) if text.contains("[projection]")));
        // The request is retained before the database is asked, so its directory comes first.
        let outcome = run(&owner, &whole);
        assert!(
            matches!(outcome, Err(Failure::Input(text)) if text.contains("operator.state_directory"))
        );
        assert_eq!(*connected.borrow(), 0);
    }

    const WORLD_RESET_DATABASE: &str = "transport_ip = \"127.0.0.1\"\nport = 5432\n\
         tls_server_name = \"db.internal\"\ndatabase = \"oteryn\"\nusername = \"owner\"\n\
         password_file = \"/etc/oteryn/ops/owner-password\"\n\
         root_ca_file = \"/etc/oteryn/ops/db-ca.pem\"\nholder_slot = 1\n";

    #[test]
    fn restore_services_needs_its_section_and_never_opens_the_operator_root() {
        let document = "[operator]\nstate_directory = \"/nonexistent/oteryn-ops-state\"\n\
             service_uid = 990\n\
             [database]\ntransport_ip = \"127.0.0.1\"\nport = 5432\n\
             tls_server_name = \"db.internal\"\ndatabase = \"oteryn\"\n\
             username = \"control_login\"\npassword_file = \"/etc/oteryn/ops/pg-password\"\n\
             root_ca_file = \"/etc/oteryn/ops/db-ca.pem\"\nholder_slot = 1\n\
             [character]\nfence_directory = \"/var/lib/oteryn/character-fence\"\n\
             authority_scope_id = \"character-primary\"\nissuer_identity = \"game-ops\"\n";
        let config = OpsConfig::parse(document.as_bytes()).unwrap();
        let connected = RefCell::new(0);
        let connect = async |_: &DatabaseConfig| {
            *connected.borrow_mut() += 1;
            Err(Failure::Unavailable("not connected in tests".into()))
        };
        let run = |words: &[&str]| {
            let arguments =
                Arguments::parse(words.iter().map(|word| (*word).to_owned()).collect()).unwrap();
            tokio::runtime::Builder::new_current_thread()
                .build()
                .unwrap()
                .block_on(dispatch(config.clone(), 0, arguments, &connect))
        };
        let missing = run(&[
            "character",
            "restore-services",
            "--notice-config",
            "/nonexistent/notice.toml",
            "--node-config",
            "/nonexistent/node.toml",
        ]);
        assert!(
            matches!(missing, Err(Failure::Usage(text)) if text.contains("[store_services.database]"))
        );
        let incomplete = run(&["character", "restore-services"]);
        assert!(matches!(
            incomplete,
            Err(Failure::Usage(RESTORE_SERVICES_USAGE))
        ));
        assert_eq!(*connected.borrow(), 0);
    }

    #[test]
    fn public_projection_resync_connects_only_the_public_projection_login() {
        let database = |username: &str, password: &str| {
            format!(
                "transport_ip = \"127.0.0.1\"\nport = 5432\ntls_server_name = \"db.internal\"\n\
                 database = \"oteryn\"\nusername = \"{username}\"\n\
                 password_file = \"/etc/oteryn/ops/{password}\"\n\
                 root_ca_file = \"/etc/oteryn/ops/db-ca.pem\"\nholder_slot = 1\n"
            )
        };
        let document = format!(
            "[operator]\nstate_directory = \"/nonexistent/oteryn-ops-state\"\nservice_uid = 990\n\
             [database]\n{}\
             [character]\nfence_directory = \"/var/lib/oteryn/character-fence\"\n\
             authority_scope_id = \"character-primary\"\nissuer_identity = \"game-ops\"\n\
             [public_projection]\nepoch_fence_file = \"/var/lib/oteryn/public-projection/epoch-fence\"\n\
             [public_projection.database]\n{}",
            database("control_login", "pg-password"),
            database("public_projection_owner", "public-projection-pg-password"),
        );
        let config = OpsConfig::parse(document.as_bytes()).unwrap();
        let block_on = |future| {
            tokio::runtime::Builder::new_current_thread()
                .build()
                .unwrap()
                .block_on(future)
        };
        let connected = RefCell::new(Vec::new());
        let connect = async |database: &DatabaseConfig| {
            connected.borrow_mut().push(database.username.clone());
            Err(Failure::Unavailable("not connected in tests".into()))
        };
        let words = |words: &[&str]| {
            Arguments::parse(words.iter().map(|word| (*word).to_owned()).collect()).unwrap()
        };
        for family in [
            "all",
            "highscores",
            "character_profile",
            "world_online",
            "world_totals",
            "character_deaths",
            "character_online_sessions",
            "world_daily_kills",
            "world_daily",
            "guild",
            "house",
        ] {
            connected.borrow_mut().clear();
            let resync = words(&[
                "public-projection",
                "resync",
                "--family",
                family,
                "--raise-epoch",
                "false",
            ]);
            let outcome = block_on(dispatch(config.clone(), 0, resync, &connect));
            assert!(matches!(outcome, Err(Failure::Unavailable(_))), "{family}");
            assert_eq!(*connected.borrow(), ["public_projection_owner"]);
        }
        connected.borrow_mut().clear();
        let raise = words(&[
            "public-projection",
            "resync",
            "--family",
            "all",
            "--raise-epoch",
            "true",
        ]);
        let outcome = block_on(dispatch(config.clone(), 0, raise, &connect));
        assert!(matches!(outcome, Err(Failure::Unavailable(_))));
        // A raise of one family, an unknown family and a missing flag are
        // refused before any login.
        connected.borrow_mut().clear();
        for refused in [
            &[
                "public-projection",
                "resync",
                "--family",
                "world_online",
                "--raise-epoch",
                "true",
            ][..],
            &[
                "public-projection",
                "resync",
                "--family",
                "unknown_family",
                "--raise-epoch",
                "false",
            ][..],
            &["public-projection", "resync", "--raise-epoch", "false"][..],
            &[
                "public-projection",
                "status",
                "--family",
                "all",
                "--raise-epoch",
                "false",
            ][..],
        ] {
            let outcome = block_on(dispatch(config.clone(), 0, words(refused), &connect));
            assert!(outcome.is_err(), "{refused:?}");
            assert!(
                !matches!(outcome, Err(Failure::Unavailable(_))),
                "{refused:?}"
            );
        }
        assert!(connected.borrow().is_empty());
    }

    use std::cell::RefCell;

    #[derive(Default)]
    struct Files(RefCell<BTreeMap<String, Vec<u8>>>);

    impl StateFiles for Files {
        fn read_optional(&self, name: &str) -> Result<Option<Vec<u8>>, Failure> {
            Ok(self.0.borrow().get(name).cloned())
        }

        fn create(&self, name: &str, content: &[u8]) -> Outcome {
            match self.0.borrow_mut().entry(name.to_owned()) {
                std::collections::btree_map::Entry::Occupied(_) => {
                    Err(Failure::Input(format!("file {name}: exists")))
                }
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert(content.to_vec());
                    Ok(())
                }
            }
        }
    }

    fn holder() -> NodeRegistrationFact {
        NodeRegistrationFact::new(
            NodeId::decode(
                &decode_uuid("node-id", "0190a8f2-7c3e-7b4a-8d2f-3e4a5b6c7d8e").unwrap(),
            )
            .unwrap(),
            4,
        )
    }

    #[test]
    fn an_uncommitted_operation_binds_no_identity() {
        let files = Files::default();
        stage_identity(&files, "aa", &holder(), "node-a").unwrap();
        assert_eq!(
            read_identity(&files, &identity_file(&holder())).unwrap(),
            None
        );
        // A corrected identity for the same holder is accepted afterwards.
        stage_identity(&files, "bb", &holder(), "node-b").unwrap();
        promote_identity(&files, "bb", &holder()).unwrap();
        assert_eq!(
            read_identity(&files, &identity_file(&holder())).unwrap(),
            Some("node-b".into())
        );
    }

    #[test]
    fn a_committed_operation_binds_its_staged_identity_once() {
        let files = Files::default();
        stage_identity(&files, "aa", &holder(), "node-a").unwrap();
        promote_identity(&files, "aa", &holder()).unwrap();
        // Promotion is idempotent for a re-reconciled commit.
        promote_identity(&files, "aa", &holder()).unwrap();
        assert_eq!(
            bind_identity(&files, &holder(), None).unwrap(),
            Some("node-a".into())
        );
        assert!(matches!(
            stage_identity(&files, "bb", &holder(), "node-b"),
            Err(Failure::Rejected(_))
        ));
        stage_identity(&files, "cc", &holder(), "node-a").unwrap();
        promote_identity(&files, "cc", &holder()).unwrap();
        // Nothing staged (a revoke, or reporting disabled) binds nothing.
        promote_identity(&files, "dd", &holder()).unwrap();
    }

    #[test]
    fn revocation_failures_exit_non_zero_naming_the_resend() {
        let world = "01934f10-7c02-7001-805b-3b1122334401";
        let channel = "01934f10-7c03-7001-805b-3b1122334401";
        assert!(revocation_outcome(Ok(Delivery::Accepted), world, channel).is_ok());
        assert!(revocation_outcome(Ok(Delivery::Superseded), world, channel).is_ok());
        for not_delivered in [
            NotDelivered::UnexpectedStatus,
            NotDelivered::Conflict,
            NotDelivered::Unauthenticated,
            NotDelivered::Unavailable,
            NotDelivered::RateLimited,
            NotDelivered::InvalidResponse,
        ] {
            let failure = revocation_outcome(Err(not_delivered), world, channel).unwrap_err();
            assert_ne!(failure.code(), 0);
            let text = failure.to_string();
            assert!(text.contains("`assignment report --world"), "{text}");
            assert!(text.contains(not_delivered.class()), "{text}");
        }
        // A 404 from a Platform without the endpoint is a definite stop.
        assert!(matches!(
            revocation_outcome(Err(NotDelivered::UnexpectedStatus), world, channel),
            Err(Failure::Rejected(_))
        ));
    }
}
