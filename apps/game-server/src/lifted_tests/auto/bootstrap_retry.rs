use crate::gameplay_transport::fresh_evidence::EvidenceUnavailable;
use crate::native_admission_source::{SourceError, http1_mtls};
use crate::node::serve::bootstrap_account_security;
use std::time::Duration;
use tokio::time::Instant;

#[tokio::test(start_paused = true)]
async fn bootstrap_transient_unavailable_is_retried() {
    let mut attempts = 0;
    let budget = Instant::now() + Duration::from_secs(2);
    let refreshed = bootstrap_account_security(None, budget, async || {
        attempts += 1;
        if attempts == 1 {
            let mut response =
                &b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n"[..];
            http1_mtls::read_response(&mut response)
                .await
                .map(|_| ())
                .map_err(EvidenceUnavailable::from)
        } else {
            Ok(())
        }
    })
    .await;
    assert_eq!(refreshed, Ok(()));
    assert_eq!(attempts, 2);

    let mut attempts = 0;
    let denied = EvidenceUnavailable::from(SourceError::Unauthorized);
    let result = bootstrap_account_security(None, budget, async || {
        attempts += 1;
        Err(denied)
    })
    .await;
    assert_eq!(result, Err(denied));
    assert_eq!(attempts, 1);

    let down = EvidenceUnavailable::from(SourceError::Unavailable);
    let budget = Instant::now() + Duration::from_millis(400);
    let result = bootstrap_account_security(None, budget, async || Err(down)).await;
    assert_eq!(result, Err(down));
    assert!(Instant::now() <= budget);
}
