//! Core part of `gameplay_transport::charm_progression`, moved unchanged from `oteryn-gameplay-dispatch`.

tokio::task_local! {
    pub static GUARD_STAGE: &'static str;
}

pub(super) fn guard_recovered(error: &crate::durability::DurabilityError, attempts: u32) {
    let (Ok(stage), Some(trace)) = (
        GUARD_STAGE.try_with(|stage| *stage),
        super::connection::diagnostic_connection_trace(),
    ) else {
        return;
    };
    let session = super::format_connection_trace(trace);
    oteryn_error_codes::emit(
        "oteryn-game-server",
        &oteryn_error_codes::Line::new(
            oteryn_error_codes::Level::Warn,
            "gameplay_transport",
            "charm_guard_recovered",
        )
        .trace(&session)
        .field("session", oteryn_error_codes::FieldValue::Token(&session))
        .field("stage", oteryn_error_codes::FieldValue::Token(stage))
        .field(
            "error",
            oteryn_error_codes::FieldValue::Token(&format!("{error:?}")),
        )
        .field(
            "attempts",
            oteryn_error_codes::FieldValue::U64(u64::from(attempts)),
        ),
    );
}
