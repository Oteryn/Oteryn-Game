use super::*;
use crate::durability::{DurabilityError, SqlxFailureClass};
use oteryn_error_codes::{FieldValue, Level, Line, emit};

/// The first failure of a pass over many Guilds. One failing Guild is logged and does not hold
/// back the Guilds behind it; the pass reports that failure once it is through.
#[derive(Debug, Default)]
pub struct GuildPassFailure(Option<GuildError>);

impl GuildPassFailure {
    /// Lost authority or a lost database fails every Guild alike, so it ends the pass at once.
    pub fn record(
        &mut self,
        job: &'static str,
        guild: GuildId,
        error: GuildError,
    ) -> Result<(), GuildError> {
        emit(
            "oteryn-game-server",
            &Line::new(Level::Warn, "social", "guild_job_failed")
                .field("job", FieldValue::Token(job))
                .field(
                    "guild",
                    FieldValue::Owned(format!("{:032x}", u128::from_be_bytes(*guild.as_bytes()))),
                )
                .field("error", FieldValue::Owned(error.to_string())),
        );
        self.keep(error)
    }

    /// Keep an already logged failure of an earlier step.
    pub(super) fn keep(&mut self, error: GuildError) -> Result<(), GuildError> {
        if ends_pass(&error) {
            return Err(error);
        }
        self.0.get_or_insert(error);
        Ok(())
    }

    pub fn finish<T>(self, pass: T) -> Result<T, GuildError> {
        self.0.map_or(Ok(pass), Err)
    }
}

fn ends_pass(error: &GuildError) -> bool {
    matches!(
        error,
        GuildError::NotCurrent
            | GuildError::Unavailable(
                DurabilityError::Unavailable
                    | DurabilityError::RootNotReady
                    | DurabilityError::RootTaskFailed
                    | DurabilityError::Database(
                        SqlxFailureClass::Transport
                            | SqlxFailureClass::Tls
                            | SqlxFailureClass::Protocol
                            | SqlxFailureClass::Pool
                            | SqlxFailureClass::Runtime
                    )
            )
    )
}

#[cfg(test)]
#[test]
fn only_lost_authority_or_database_ends_a_guild_pass() {
    for error in [
        GuildError::NotCurrent,
        GuildError::Unavailable(DurabilityError::RootNotReady),
        GuildError::Unavailable(DurabilityError::Database(SqlxFailureClass::Transport)),
    ] {
        assert!(GuildPassFailure::default().keep(error).is_err());
    }
    let mut failure = GuildPassFailure::default();
    for error in [
        GuildError::Unavailable(DurabilityError::Database(SqlxFailureClass::Database(None))),
        GuildError::Unavailable(DurabilityError::InvalidStoredState),
    ] {
        assert!(failure.keep(error).is_ok());
    }
    assert!(matches!(
        failure.finish(()),
        Err(GuildError::Unavailable(DurabilityError::Database(_)))
    ));
}
