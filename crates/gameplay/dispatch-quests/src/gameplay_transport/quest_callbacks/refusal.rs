//! Names the check that refused one quest USE.

use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::cell::Cell;
use std::panic::Location;

pub type Site = &'static Location<'static>;

tokio::task_local! {
    static REFUSED_AT: Cell<Option<Site>>;
}

/// The refusal of the calling check. A STEP goes through the same checks and is not noted.
#[track_caller]
pub fn refused() -> UseDisposition {
    let site = Location::caller();
    let _ = REFUSED_AT.try_with(|last| last.set(Some(site)));
    UseDisposition::Rejected
}

/// Once a callback starts a bounded commit whose result drives publication,
/// keep its reserved world state alive until that result is resolved.
pub async fn finish_quest_use(
    deadline: tokio::time::Instant,
    publication: &std::sync::atomic::AtomicBool,
    key: &str,
    operation: impl Future<Output = UseDisposition>,
) -> UseDisposition {
    let mut operation = Box::pin(REFUSED_AT.scope(Cell::new(None), async {
        let result = operation.await;
        (result, REFUSED_AT.with(Cell::get))
    }));
    let (result, site) = match tokio::time::timeout_at(deadline, operation.as_mut()).await {
        Ok(ended) => ended,
        Err(_) if publication.load(std::sync::atomic::Ordering::Relaxed) => operation.await,
        Err(_) => (UseDisposition::Rejected, None),
    };
    if result == UseDisposition::Rejected {
        let at = site.map_or_else(
            || "unnamed".to_owned(),
            |site| format!("{}:{}", site.file(), site.line()),
        );
        oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
            "event=quest_use_refused key={key} at={at}"
        ));
    }
    result
}
