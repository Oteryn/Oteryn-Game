//! Guardian quest receipt composes with the existing compound world reset.
use crate::bestiary_postgres_harness as fixture;
#[test]
fn worldchg_postgres_fire_feathered_guardian_completion_waits_for_quara_reset()
-> fixture::TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new().stack_size(64<<20).spawn(move ||->Result<(),String> {
        fixture::runtime().map_err(fixture::debug)?.block_on(async {
            let start=std::time::Instant::now();
            let h=fixture::Harness::create(admin,"worldchg_fire_feathered",true).await?;
            let result=exercise(&h).await;h.cleanup().await?;result?;
            assert!(start.elapsed().as_secs_f64()>1.0);
            println!("WORLDCHG-Q PG EXECUTED: native FireFeathered Guardian orbcompletion+Worldcondition atomicreceipt,replay,incomplete refusal,compoundQuarareset; elapsed={:?}",start.elapsed());
            Ok::<(),Box<dyn std::error::Error>>(())
        }).map_err(fixture::debug)
    })?.join().map_err(|_|"FireFeathered PG thread failed")?.map_err(Into::into)
}
include!(
    "../../../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/fire_feathered/guardian_case.rs"
);
