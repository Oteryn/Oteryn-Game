use super::{DurabilityError, SqlxFailureClass};
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Clone, Default)]
struct Observations {
    drops: Arc<AtomicUsize>,
    formats: Arc<AtomicUsize>,
}

struct PayloadProbe(Observations, Option<&'static str>);

impl Drop for PayloadProbe {
    fn drop(&mut self) {
        self.0.drops.fetch_add(1, Ordering::SeqCst);
    }
}

impl fmt::Display for PayloadProbe {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.formats.fetch_add(1, Ordering::SeqCst);
        formatter.write_str("WP3_TEST_UNTRUSTED_PAYLOAD")
    }
}

impl fmt::Debug for PayloadProbe {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, formatter)
    }
}

impl std::error::Error for PayloadProbe {}

impl sqlx::error::DatabaseError for PayloadProbe {
    fn code(&self) -> Option<std::borrow::Cow<'_, str>> {
        self.1.map(std::borrow::Cow::Borrowed)
    }

    fn message(&self) -> &str {
        "redacted-test-database-error"
    }

    fn as_error(&self) -> &(dyn std::error::Error + Send + Sync + 'static) {
        self
    }

    fn as_error_mut(&mut self) -> &mut (dyn std::error::Error + Send + Sync + 'static) {
        self
    }

    fn into_error(self: Box<Self>) -> Box<dyn std::error::Error + Send + Sync + 'static> {
        self
    }

    fn kind(&self) -> sqlx::error::ErrorKind {
        sqlx::error::ErrorKind::Other
    }
}

#[test]
fn sqlx_payload_is_classified_then_destroyed_without_formatting() {
    let seen = Observations::default();
    let error = DurabilityError::from(sqlx::Error::Tls(Box::new(PayloadProbe(seen.clone(), None))));

    assert!(matches!(
        error,
        DurabilityError::Database(SqlxFailureClass::Tls)
    ));
    assert_eq!(seen.drops.load(Ordering::SeqCst), 1);
    assert_eq!(seen.formats.load(Ordering::SeqCst), 0);
    assert!(!format!("{error}").contains("WP3_TEST_UNTRUSTED_PAYLOAD"));
    assert!(!format!("{error:?}").contains("WP3_TEST_UNTRUSTED_PAYLOAD"));
    assert_eq!(seen.formats.load(Ordering::SeqCst), 0);
}

#[test]
fn database_commit_rejection_is_definitive_without_payload_retention() {
    let seen = Observations::default();
    let error = DurabilityError::from_commit_error(sqlx::Error::Database(Box::new(PayloadProbe(
        seen.clone(),
        None,
    ))));

    assert!(matches!(error, DurabilityError::CommitRejected));
    assert_eq!(seen.drops.load(Ordering::SeqCst), 1);
    assert_eq!(seen.formats.load(Ordering::SeqCst), 0);
}

#[test]
fn non_database_commit_error_stays_ambiguous_without_payload_retention() {
    let seen = Observations::default();
    let error = DurabilityError::from_commit_error(sqlx::Error::Tls(Box::new(PayloadProbe(
        seen.clone(),
        None,
    ))));

    assert!(matches!(error, DurabilityError::CommitOutcomeUnknown));
    assert_eq!(seen.drops.load(Ordering::SeqCst), 1);
    assert_eq!(seen.formats.load(Ordering::SeqCst), 0);
}

#[test]
fn commit_connection_errors_and_unknown_resolution_require_reconciliation() {
    for code in ["08006", "08007", "40003"] {
        let error =
            sqlx::Error::Database(Box::new(PayloadProbe(Observations::default(), Some(code))));
        assert!(matches!(
            DurabilityError::from_commit_error(error),
            DurabilityError::CommitOutcomeUnknown
        ));
    }
}

#[test]
fn a_condition_of_the_server_is_not_an_error_of_the_statement() {
    let failure =
        |code| sqlx::Error::Database(Box::new(PayloadProbe(Observations::default(), Some(code))));
    for code in [
        "40001", "53000", "53100", "53200", "53300", "57P01", "57P02", "57P03", "58000", "58030",
    ] {
        let error = DurabilityError::from(failure(code));
        assert!(
            matches!(
                error,
                DurabilityError::Database(SqlxFailureClass::ServerCondition)
            ),
            "{code}: {error:?}"
        );
        // An answered COMMIT stays a rejection; the class never leaves a COMMIT.
        assert!(matches!(
            DurabilityError::from_commit_error(failure(code)),
            DurabilityError::CommitRejected
        ));
    }
    assert!(matches!(
        DurabilityError::from(failure("40P01")),
        DurabilityError::Database(SqlxFailureClass::Deadlock)
    ));
    // Errors of the statement or of the row, and neighbours of the codes above.
    for code in ["22003", "23503", "40002", "54000", "57P04", "P0001"] {
        assert!(
            matches!(
                DurabilityError::from(failure(code)),
                DurabilityError::Database(SqlxFailureClass::Database(_))
            ),
            "{code}"
        );
    }
}

#[test]
fn bounded_statement_refusals_keep_commit_certainty_and_drop_payloads() {
    for code in ["55P03", "57014", "25P04", "42501", "23505", "OTN02"] {
        let seen = Observations::default();
        let error = DurabilityError::from(sqlx::Error::Database(Box::new(PayloadProbe(
            seen.clone(),
            Some(code),
        ))));
        if matches!(code, "55P03" | "57014" | "25P04") {
            assert!(matches!(
                error,
                DurabilityError::Database(SqlxFailureClass::RetryableStatement)
            ));
        } else {
            assert!(matches!(
                error,
                DurabilityError::Database(SqlxFailureClass::Database(_))
            ));
        }
        let committed = DurabilityError::from_commit_error(sqlx::Error::Database(Box::new(
            PayloadProbe(seen.clone(), Some(code)),
        )));
        if code == "25P04" {
            assert!(matches!(
                committed,
                DurabilityError::CommitTransactionTimeout
            ));
        } else {
            assert!(matches!(committed, DurabilityError::CommitRejected));
        }
        assert_eq!(seen.drops.load(Ordering::SeqCst), 2);
        assert_eq!(seen.formats.load(Ordering::SeqCst), 0);
    }
}
