//! Restartable private journal delivery beside the coin worker; no client needed.
use super::*;
use crate::durability::journal::ProducerStore;
use crate::native_admission_source::journal::publisher::{
    JournalDescriptor, JournalExportConfig, JournalRateGate, MtlsJournalPeer, Publisher,
};
use crate::node::{
    runtime_status::workers::{self, Worker},
    scheduler_diagnostics::pass,
};

pub(super) struct PreparedJournal {
    pub(super) leaf: CertificateDer<'static>,
    publishers: Vec<Publisher<MtlsJournalPeer>>,
    source_authority: String,
}

fn configured(
    config: &NodeConfig,
    gameplay_chain: &[CertificateDer<'static>],
) -> Result<Option<PreparedJournal>, BootError> {
    if !config.game_journal_items_export_enabled {
        return Ok(None);
    }
    let journal = config.journal.as_ref().ok_or_else(|| invalid("journal"))?;
    let secret = |key: &'static str, path: &std::path::Path, max| {
        read_file(key, path, FileClass::Secret, effective_uid(), max)
    };
    let platform = &config.platform;
    let roots = certificates(&secret(
        "platform.trust_roots_file",
        &platform.trust_roots_file,
        MAX_PEM_BYTES,
    )?)
    .map_err(|_| invalid("journal"))?;
    let chain = certificates(&secret(
        "journal.client_certificate_file",
        &journal.client_certificate_file,
        MAX_PEM_BYTES,
    )?)
    .map_err(|_| invalid("journal"))?;
    let leaf = chain.first().cloned().ok_or_else(|| invalid("journal"))?;
    let key = private_key(
        "journal.client_key_file",
        &secret(
            "journal.client_key_file",
            &journal.client_key_file,
            MAX_GAMEPLAY_KEY_BYTES,
        )?,
    )?;
    let mut paths = vec![&platform.client_certificate_file];
    paths.extend(
        platform
            .runtime_status
            .as_ref()
            .map(|c| &c.client_certificate_file),
    );
    paths.extend(
        platform
            .account_characters
            .as_ref()
            .map(|c| &c.client_certificate_file),
    );
    paths.extend(
        platform
            .character_commands
            .as_ref()
            .map(|c| &c.client_certificate_file),
    );
    paths.extend(platform.bazaar.as_ref().map(|c| &c.client_certificate_file));
    paths.extend(
        platform
            .public_projections
            .as_ref()
            .filter(|c| c.enabled)
            .map(|c| &c.client_certificate_file),
    );
    paths.extend(
        platform
            .world_event_outcomes
            .as_ref()
            .filter(|c| c.enabled)
            .map(|c| &c.client_certificate_file),
    );
    let other = paths
        .into_iter()
        .map(|p| {
            certificates(&secret("journal.identity_separation", p, MAX_PEM_BYTES)?)
                .map_err(|_| invalid("journal.identity_separation"))
        })
        .collect::<Result<Vec<_>, BootError>>()?;
    // Compare the same listener identity held for serving, including when its active selector
    // has rotated since boot. Only the listener's pair loader resolves that configured path.
    let refs = std::iter::once(gameplay_chain)
        .chain(other.iter().map(Vec::as_slice))
        .collect::<Vec<_>>();
    let descriptor = JournalDescriptor::new(
        (platform.endpoint.ip().to_string(), platform.endpoint.port()),
        platform.peer_name.clone(),
        roots,
        chain,
        key,
        &refs,
    )
    .map_err(|_| invalid("journal.identity_separation"))?;
    let gate = JournalRateGate::default();
    let publishers = (0..4)
        .map(|_| {
            Publisher::new(
                JournalExportConfig {
                    game_journal_items_export_enabled: true,
                    ..Default::default()
                },
                MtlsJournalPeer::with_gate(descriptor.clone(), gate.clone()),
                journal.source_authority.clone(),
            )
            .map_err(|_| invalid("journal.source_authority"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Some(PreparedJournal {
        leaf,
        publishers,
        source_authority: journal.source_authority.clone(),
    }))
}

pub(super) fn prepare(
    config: &NodeConfig,
    gameplay_chain: &[CertificateDer<'static>],
) -> Option<PreparedJournal> {
    match configured(config, gameplay_chain) {
        Ok(value) => value,
        Err(_) => {
            super::emit(
                super::PROCESS,
                &oteryn_error_codes::Line::new(
                    oteryn_error_codes::Level::Error,
                    "node",
                    "game_journal_configuration",
                )
                .code(BootErrorKind::ConfigInvalid.code())
                .field("reason", oteryn_error_codes::FieldValue::Token("invalid")),
            );
            None
        }
    }
}

/// Refuses a further Channel that is served with the Journal identity. `prepare` has already
/// compared the first Channel.
pub(super) fn check_further<'a>(
    journal: Option<&PreparedJournal>,
    mut further: impl Iterator<Item = &'a [CertificateDer<'static>]>,
) -> Result<(), BootError> {
    let Some(journal) = journal else {
        return Ok(());
    };
    let leaf = std::slice::from_ref(&journal.leaf);
    if further.any(|chain| certificate_key_conflicts(chain, &[leaf])) {
        return Err(invalid("channels.certificate_chain_file"));
    }
    Ok(())
}

pub(super) async fn run(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    mut configured: Option<PreparedJournal>,
    stop: &CancellationToken,
) {
    let outbox = ProducerStore { root, authority };
    workers::started(Worker::Journal);
    let mut ticks = tokio::time::interval(Duration::from_millis(250));
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        if first(ticks.tick(), stop.cancelled()).await.is_none() {
            break;
        }
        let pass = pass(
            Worker::Journal,
            "journal_pass",
            Some(Duration::from_millis(250)),
        );
        let maintenance_ok = outbox.maintenance().await.is_ok();
        let Some(journal) = configured.as_mut() else {
            pass.finish(maintenance_ok);
            continue;
        };
        // The shared peer gate limits the pool to 120 requests/minute and
        // one in-flight exchange for the consumer peer. Drain a bounded due batch, not
        // one stream per timer tick. Cancellation leaves expiring claims.
        let Some(delivered) = first(
            outbox.deliver_due(&journal.source_authority, &mut journal.publishers),
            stop.cancelled(),
        )
        .await
        else {
            break;
        };
        pass.finish(maintenance_ok && delivered.is_ok());
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::node::config::tests::NODE;
    use crate::node::serve::{fixture_tls_ca, fixture_tls_leaf};
    use base64::Engine as _;
    use rcgen::ExtendedKeyUsagePurpose::{ClientAuth, ServerAuth};
    use std::fs::{self, DirBuilder, OpenOptions};
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, symlink};
    use std::path::PathBuf;

    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write_pem(path: &Path, label: &str, bytes: &[u8]) -> std::io::Result<()> {
        let body = base64::engine::general_purpose::STANDARD.encode(bytes);
        writeln!(
            OpenOptions::new()
                .mode(0o600)
                .write(true)
                .create_new(true)
                .open(path)?,
            "-----BEGIN {label}-----\n{body}\n-----END {label}-----"
        )
    }

    #[test]
    fn journal_keeps_the_loaded_listener_chain_after_active_rotation()
    -> Result<(), Box<dyn std::error::Error>> {
        let path = fs::canonicalize(std::env::temp_dir())?.join(format!(
            "oteryn-journal-listener-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        DirBuilder::new().mode(0o700).create(&path)?;
        let scratch = Scratch(path);
        for generation in ["first", "second"] {
            DirBuilder::new()
                .mode(0o700)
                .create(scratch.0.join(generation))?;
        }
        let ca = fixture_tls_ca()?;
        let evidence = fixture_tls_leaf(&ca, "evidence.test", vec![ClientAuth])?;
        let outcomes = fixture_tls_leaf(&ca, "outcomes.test", vec![ClientAuth])?;
        let gameplay = fixture_tls_leaf(&ca, "localhost", vec![ServerAuth])?;
        let journal = fixture_tls_leaf(&ca, "localhost", vec![ClientAuth, ServerAuth])?;
        for (filename, leaf) in [
            ("ca.crt", ca.der()),
            ("evidence.crt", evidence.cert.der()),
            ("outcomes.crt", outcomes.cert.der()),
            ("first/chain", gameplay.cert.der()),
            ("second/chain", journal.cert.der()),
            ("journal.crt", journal.cert.der()),
        ] {
            write_pem(&scratch.0.join(filename), "CERTIFICATE", leaf.as_ref())?;
        }
        write_pem(
            &scratch.0.join("journal.key"),
            "PRIVATE KEY",
            &journal.signing_key.serialize_der(),
        )?;
        let active = scratch.0.join("active");
        symlink("first", &active)?;
        let uid = effective_uid();
        let directory = crate::node::secure_file::open_listener_pair_directory(&active, uid)
            .map_err(|error| format!("listener directory: {error:?}"))?;
        let gameplay_chain = certificates(
            &crate::node::secure_file::read_in(
                &directory,
                "chain",
                FileClass::Secret,
                uid,
                MAX_PEM_BYTES,
            )
            .map_err(|error| format!("listener chain: {error:?}"))?,
        )
        .map_err(|_| "parse listener chain")?;
        symlink("second", scratch.0.join("next"))?;
        fs::rename(scratch.0.join("next"), &active)?;

        let document = format!(
            "game_journal_items_export_enabled=true\n[journal]\nsource_authority=\"OTERYN_GAME_JOURNAL\"\nclient_certificate_file=\"/fixture/journal.crt\"\nclient_key_file=\"/fixture/journal.key\"\n{NODE}"
        );
        let mut config = NodeConfig::parse(document.as_bytes())
            .map_err(|error| format!("Journal fixture config: {error:?}"))?;
        config.listener.certificate_chain_file = active.join("chain");
        config.platform.trust_roots_file = scratch.0.join("ca.crt");
        config.platform.client_certificate_file = scratch.0.join("evidence.crt");
        // The default configuration enables T94, so its identity is part of
        // Journal's mandatory separation checks even without an explicit section.
        let outcomes = config
            .platform
            .world_event_outcomes
            .as_mut()
            .filter(|config| config.enabled)
            .ok_or("default outcomes identity")?;
        outcomes.client_certificate_file = scratch.0.join("outcomes.crt");
        let export = config.journal.as_mut().ok_or("Journal config")?;
        export.client_certificate_file = scratch.0.join("journal.crt");
        export.client_key_file = scratch.0.join("journal.key");

        let prepared = configured(&config, &gameplay_chain)
            .map_err(|error| error.to_string())?
            .ok_or("Journal publication was disabled")?;
        assert_eq!(&prepared.leaf, journal.cert.der());
        assert_eq!(prepared.publishers.len(), 4);
        // A further Channel with the Journal certificate, or with another one of the same key.
        let reissued = rcgen::CertificateParams::new(vec!["reissued.test".into()])?
            .self_signed(&journal.signing_key)?;
        let own = gameplay_chain.as_slice();
        for shared in [journal.cert.der(), reissued.der()] {
            let shared = std::slice::from_ref(shared);
            assert!(matches!(
                check_further(Some(&prepared), [own, shared].into_iter()),
                Err(BootError::Startup(StartupError::Invalid {
                    key: "channels.certificate_chain_file"
                }))
            ));
            assert!(check_further(None, [own, shared].into_iter()).is_ok());
        }
        assert!(check_further(Some(&prepared), [own].into_iter()).is_ok());
        assert!(configured(&config, std::slice::from_ref(journal.cert.der())).is_err());
        Ok(())
    }
}
