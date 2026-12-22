//! Pins how many durable passes one uncontended fresh admission uses, by source file.
//!
//! The admission ends before the join snapshot, so the snapshot's passes are not in the table.
//! The table names the file that checked the holder out. A changed count is a changed login cost:
//! explain it in the PR, then set the new number.
use super::fixture::{Harness, debug};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async as run;
use super::{Dependencies, TestResult};
use std::collections::BTreeMap;

const DURABLE: &str = "crates/gameplay/durability/src/durability/";

/// Counted by reading the code, NOT yet confirmed by a run. The first PostgreSQL run replaces it.
const PASSES: &[(&str, u64)] = &[
    ("account_badge.rs", 1),
    ("admission_authority_guards.rs", 1),
    ("bed_regen.rs", 1),
    ("channel_switch.rs", 1),
    ("character_authority.rs", 9),
    ("character_build/persistence.rs", 3),
    ("character_condition_snapshot.rs", 1),
    ("character_death.rs", 2),
    ("character_equipment.rs", 1),
    ("character_hazard.rs", 1),
    ("character_home_town.rs", 1),
    ("character_known_spells.rs", 2),
    ("character_last_position.rs", 1),
    ("character_last_position/house.rs", 1),
    ("character_promotion.rs", 1),
    ("character_stance.rs", 1),
    ("character_title.rs", 1),
    ("charm_state.rs", 1),
    ("daily_reward_delivery.rs", 1),
    ("fresh_admission/commit.rs", 1),
    ("fresh_admission/lifecycle.rs", 1),
    ("fresh_admission/reconciliation.rs", 2),
    ("fresh_admission_composition.rs", 2),
    ("hunting_stamina.rs", 1),
    ("item_use/gourmet.rs", 1),
    ("monk_state.rs", 1),
    ("native_admission_source.rs", 10),
    ("npc_travel.rs", 1),
    ("platform_streams/enforcement/namelock.rs", 1),
    ("runtime_scope_assignment.rs", 3),
    ("spell_familiar_group.rs", 1),
    ("staff/tools/live.rs", 1),
    ("starter_grant.rs", 1),
];

#[test]
fn one_fresh_admission_uses_the_pinned_durable_passes_postgres() -> TestResult {
    use crate::foundation::admission_authority_publication::{
        AdmissionAuthorityGuardKeyV1, AdmissionAuthorityPublicationV1,
    };
    use crate::foundation::{AuthenticatedTransportRefV1, CharacterId, GameSessionId};
    use crate::gameplay_transport::FreshAdmissionAttempt;
    use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};

    run(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "fresh_pass_count", true, false).await?;
        let result: TestResult = async {
            let source = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_secs();
            let mut runtime = super::fresh_fixture::fresh::Source::new(i64::try_from(now)?)?;
            runtime
                .rows
                .retain(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
            let publication =
                AdmissionAuthorityPublicationV1::prepare(&runtime, i64::try_from(now)?)
                    .map_err(debug)?;
            h.root
                .publish_runtime_readiness(&h.node, &publication)
                .await
                .map_err(debug)?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let deps = Dependencies::new()?;
            let mut owner = deps.owner(&h, &authority);
            owner.evidence = &source.evidence;
            let token = super::house_transfer_fixtures::RecoverySource::fresh_token(91)?;
            let session = GameSessionId::decode(&super::fixture::id(91)).map_err(debug)?;
            let attempt = FreshAdmissionAttempt {
                character_id: CharacterId::decode(&super::fixture::id(41)).map_err(debug)?,
                admission_material: token.as_bytes(),
                game_session_id: session,
                transport: AuthenticatedTransportRefV1::decode(&[91; 16]).map_err(debug)?,
                supported_capabilities: &[],
            };

            let (admitted, ledger) = crate::durability::observe_passes(owner.admit(attempt)).await;
            let admitted = admitted.map_err(debug)?;
            assert_eq!(admitted.game_session_id, session);
            assert!(
                matches!(
                    admitted.first_entry,
                    FirstEntryOutcome::Positioned | FirstEntryOutcome::Reconciled
                ),
                "the counted admission must be playable: {:?}",
                admitted.first_entry
            );
            // Printed before the comparison so that a red run shows the real table.
            eprintln!(
                "PG_EXECUTED fresh_pass_count passes={} statements={}",
                ledger.passes.len(),
                ledger.passes.iter().map(|pass| pass.statements).sum::<u64>()
            );
            let (report, counted) = summarize(&ledger);
            eprintln!("{report}");
            assert_eq!(ledger.overflow, 0, "the ledger was too small");
            assert_eq!(ledger.open, 0, "a pass outlived the admission");
            assert!(
                ledger.passes.iter().all(|pass| pass.finished),
                "an uncontended admission dropped a pass\n{report}"
            );
            let changes = changes(&counted);
            assert!(
                changes.is_empty(),
                "the durable passes of one admission changed:\n{changes}{report}"
            );
            Ok(())
        }
        .await;
        let cleanup = h.cleanup().await;
        result?;
        cleanup
    })
}

fn short(file: &'static str) -> &'static str {
    file.strip_prefix(DURABLE).unwrap_or(file)
}

/// The full table by call site, and the passes per file.
fn summarize(ledger: &crate::durability::PassLedger) -> (String, BTreeMap<&'static str, u64>) {
    use std::fmt::Write as _;
    let mut sites = BTreeMap::<(&str, u32), (u64, u64, std::time::Duration)>::new();
    let mut files = BTreeMap::new();
    for pass in &ledger.passes {
        let file = short(pass.site.file());
        *files.entry(file).or_default() += 1;
        let entry = sites.entry((file, pass.site.line())).or_default();
        entry.0 += 1;
        entry.1 += pass.statements;
        entry.2 += pass.held;
    }
    let mut report = String::new();
    for ((file, line), (passes, statements, held)) in sites {
        let _ = writeln!(
            report,
            "pass_site {file}:{line} passes={passes} statements={statements} held_us={}",
            held.as_micros()
        );
    }
    for (site, count) in &ledger.refused {
        let _ = writeln!(
            report,
            "refused_site {}:{} count={count}",
            short(site.file()),
            site.line()
        );
    }
    (report, files)
}

/// Every file whose count differs from [`PASSES`], one line each.
fn changes(counted: &BTreeMap<&'static str, u64>) -> String {
    use std::fmt::Write as _;
    let pinned: BTreeMap<_, _> = PASSES.iter().copied().collect();
    let files: std::collections::BTreeSet<_> = pinned.keys().chain(counted.keys()).collect();
    let mut out = String::new();
    for file in files {
        let (was, is) = (pinned.get(file), counted.get(file));
        if was != is {
            let _ = writeln!(
                out,
                "  {file}: pinned {} counted {}",
                was.copied().unwrap_or(0),
                is.copied().unwrap_or(0)
            );
        }
    }
    out
}

#[test]
fn a_changed_pass_count_names_the_added_and_the_missing_file() {
    let pinned: BTreeMap<_, _> = PASSES.iter().copied().collect();
    assert_eq!(pinned.len(), PASSES.len(), "a file is listed twice");
    assert_eq!(changes(&pinned), "");
    let mut counted = pinned;
    counted.remove("charm_state.rs");
    counted.insert("new_owner.rs", 2);
    assert_eq!(
        changes(&counted),
        "  charm_state.rs: pinned 1 counted 0\n  new_owner.rs: pinned 0 counted 2\n"
    );
}
