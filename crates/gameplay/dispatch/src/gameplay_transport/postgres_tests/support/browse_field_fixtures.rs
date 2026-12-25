//! I18: command 440 opens a virtual view; command 9 alone changes durable custody.

#[path = "../browse_field/fixture.rs"]
mod fixture;
#[path = "../browse_field/wire.rs"]
mod wire;

use super::{AdmittedSession, TestResult, fixture::Harness};
use crate::gameplay_transport::ComposedFreshAdmission;

const BAG: &str = "oteryn:item.tibia.i2854";
const COIN: &str = "oteryn:item.tibia.i3031";
pub(super) const FIELD: oteryn_protocol_oteryn::item_view::WorldTilePosition =
    oteryn_protocol_oteryn::item_view::WorldTilePosition {
        x: 7,
        y: 0,
        floor: 7,
    };

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Case {
    Backpack,
    Nested,
    Navigation,
    Paging,
    RetryGroundRead,
    Autowalk,
    StackOrder,
}

pub(super) fn run_case(case: Case) -> TestResult {
    run_with_client(case, async move |owner, admitted, harness| {
        wire::exercise(owner, admitted, harness, case).await
    })
}

pub(super) fn run_with_client(
    case: Case,
    drive: impl AsyncFnOnce(
        &ComposedFreshAdmission<'_, '_, '_>,
        AdmittedSession,
        &Harness,
    ) -> TestResult<Option<Vec<u8>>>
    + Send
    + 'static,
) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        eprintln!("BROWSE_FIELD POSTGRES_CASE_SKIPPED: admin URL is absent");
        return Ok(());
    }
    // Boot loads this catalogue; here the first carried drop would parse it inside its held pass.
    oteryn_gameplay_quests::quest::reward_callbacks::embedded_callbacks()?;
    // The real connection/composed owner has the same stack requirement as
    // the neighbouring item-loop and container-view dispatch cases.
    std::thread::Builder::new()
        .name(format!("browse-field-{case:?}"))
        .stack_size(256 << 20)
        .spawn(move || fixture::scenario(case, drive).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "browse-field PostgreSQL case panicked")??;
    eprintln!("BROWSE_FIELD POSTGRES_CASE_COMPLETED {case:?}");
    Ok(())
}
