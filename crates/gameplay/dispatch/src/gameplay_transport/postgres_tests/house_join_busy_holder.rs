//! W18: a House join reads the services of its snapshot while other owners keep the durability
//! holder. A read that gave up on the busy holder is made again before the join deadline, and
//! the join keeps its place in the holder queue between its reads.
use super::house_transfer_fixtures::{
    RecoverySource, TRANSFER_TEST_HOUSE as HOUSE, hold_holder, initialize_transfer_source,
    prepare_owned_session, prepare_transfer_scene,
};
use super::*;
use crate::durability::{CheckoutOutcome, DurabilityRoot, ROOT_RECOVERY_WINDOW};
use crate::foundation::{MessageType, decode_wire_envelope};
use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
use crate::gameplay_transport::connection::{
    AdmissionRefusal, FreshAdmissionAttempt, FreshAdmissionAuthority, IDLE_LIVENESS,
    serve_admitted_by,
};
use oteryn_protocol_oteryn::actor_spell_catalog::{
    CAPABILITY_ACTOR_SPELL_CATALOG_V1, SpellCatalogEntry,
};
use tokio::io::AsyncReadExt;

/// The composed owner, except that the first catalogue read meets a holder another owner took
/// and gives up, as a read with a window shorter than the join's does.
struct Bootstrap<'a, 'r, 'c, 's> {
    owner: &'a ComposedFreshAdmission<'r, 'c, 's>,
    original: AdmittedSession,
    reads: Cell<usize>,
    kept_place: Cell<bool>,
    refused: Cell<bool>,
}

impl FreshAdmissionAuthority for Bootstrap<'_, '_, '_, '_> {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    fn admission_durability_root(&self) -> Option<&DurabilityRoot> {
        Some(self.owner.root)
    }

    async fn house_scope_ack(&self, _: AdmittedSession) -> Result<Option<(u64, Vec<u8>)>, ()> {
        self.owner.house_scope_ack(self.original).await
    }

    async fn observe_spell_catalog(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
    ) -> Option<Vec<SpellCatalogEntry>> {
        self.reads.set(self.reads.get() + 1);
        if self.reads.get() == 1 {
            // The acknowledgement read has ended and nothing is refused yet.
            self.kept_place.set(self.owner.root.has_holder_waiter());
            hold_holder(self.owner.root, Duration::from_millis(300)).ok()?;
            self.refused.set(matches!(
                self.owner.root.checkout_semantic_pass().checkout_outcome(),
                CheckoutOutcome::Busy(_)
            ));
            return None;
        }
        // Proves that the repeated read has the holder again.
        self.owner.house_scope_ack(self.original).await.ok()??;
        Some(Vec::new())
    }
}

#[test]
fn a_house_join_reads_its_services_again_after_a_busy_holder() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("house-join-busy-holder", move || {
        run(async |admin| {
            let h =
                Harness::create_with_admission_seed(admin, "house_join_busy", true, false).await?;
            let result = join_house(&h).await;
            h.cleanup().await?;
            result
        })
    })
}

async fn join_house(h: &Harness) -> TestResult {
    let evidence = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let (content, cells, deps) = prepare_transfer_scene(h).await?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = content.active();
    owner.movement_cells = (&cells).into();
    owner.evidence = &evidence.evidence;
    let source =
        initialize_transfer_source(h, &owner, &deps, cells.scope().generation_digest).await?;
    let mut body = vec![8, 1, 18, HOUSE.len() as u8];
    body.extend_from_slice(HOUSE.as_bytes());
    let inside = owner
        .house_transfer(source, 1, &body)
        .await
        .into_result()
        .map_err(|_| "House handoff outcome")?
        .0
        .ok_or("House handoff")?;
    h.root.await_ready().await.map_err(debug)?;
    assert!(
        owner
            .observe_achievement_notice_facts(inside)
            .await
            .is_some(),
        "a login into the House sends the achievement notices"
    );

    let mut joining = inside;
    joining.continuity.selected_capabilities = SelectedCapabilities::select(
        &[OfferedCapability {
            id: CAPABILITY_ACTOR_SPELL_CATALOG_V1,
            requires: &[],
        }],
        &[CAPABILITY_ACTOR_SPELL_CATALOG_V1],
    )
    .ok_or("fixture selection")?;
    let boot = Bootstrap {
        owner: &owner,
        original: inside,
        reads: Cell::new(0),
        kept_place: Cell::new(false),
        refused: Cell::new(false),
    };
    h.root.await_ready().await.map_err(debug)?;

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let deadline = tokio::time::Instant::now() + ROOT_RECOVERY_WINDOW;
    let frame = tokio::time::timeout(ROOT_RECOVERY_WINDOW * 2, async {
        let mut serving = std::pin::pin!(DurabilityRoot::with_holder_owner(serve_admitted_by(
            &mut server,
            joining,
            &boot,
            IDLE_LIVENESS,
            Some(deadline),
        )));
        let mut reading = std::pin::pin!(async {
            let len = client.read_u32().await?;
            let mut frame = vec![0; usize::try_from(len)?];
            client.read_exact(&mut frame).await?;
            Ok::<_, Box<dyn std::error::Error>>(frame)
        });
        tokio::select! {
            biased;
            frame = reading.as_mut() => frame,
            // The answer of a refused join is already in the stream.
            _ = serving.as_mut() => reading.await,
        }
    })
    .await??;

    assert!(
        boot.refused.get(),
        "the first read must meet the busy holder"
    );
    let answer = decode_wire_envelope(&frame).map_err(debug)?.message_type();
    assert_ne!(
        answer,
        MessageType::ProtocolError,
        "a read refused by the busy holder must not refuse the join"
    );
    assert_eq!(boot.reads.get(), 2, "the refused read is made once more");
    assert!(
        boot.kept_place.get(),
        "the join keeps its queue place between two reads"
    );
    h.root.await_ready().await.map_err(debug)?;
    eprintln!("POSTGRES_CASE_COMPLETED house_join_busy_holder");
    Ok(())
}
