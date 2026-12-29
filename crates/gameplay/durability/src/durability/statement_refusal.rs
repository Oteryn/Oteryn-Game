//! Names what PostgreSQL refused when the SQLSTATE has no registered meaning.

use oteryn_error_codes::{FieldValue, Level, Line};

/// Names only: the message, the detail and the statement can carry values of a player.
pub(super) fn log(error: &dyn sqlx::error::DatabaseError) {
    let routine = error
        .try_downcast_ref::<sqlx::postgres::PgDatabaseError>()
        .and_then(sqlx::postgres::PgDatabaseError::r#where)
        .and_then(raising_function)
        .unwrap_or_else(|| "none".to_owned());
    oteryn_error_codes::emit(
        "oteryn-game-server",
        &Line::new(Level::Warn, "durability", "db_statement_refused")
            .field(
                "sqlstate",
                FieldValue::Owned(error.code().unwrap_or_default().into_owned()),
            )
            .field(
                "constraint",
                FieldValue::Owned(error.constraint().unwrap_or("none").to_owned()),
            )
            .field("routine", FieldValue::Owned(routine)),
    );
}

/// `PL/pgSQL function game_x() line 12 at RAISE` becomes `game_x:12`.
fn raising_function(context: &str) -> Option<String> {
    let rest = context.split_once("PL/pgSQL function ")?.1;
    let (name, rest) = rest.split_once('(')?;
    let line: String = rest
        .split_once(" line ")?
        .1
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    Some(format!("{name}:{line}"))
}

#[cfg(test)]
mod tests {
    use super::raising_function;

    #[test]
    fn a_refusal_names_its_function_and_line_only() {
        assert_eq!(
            raising_function("PL/pgSQL function game_lamp(uuid) line 12 at RAISE\nSQL statement"),
            Some("game_lamp:12".to_owned())
        );
        assert_eq!(raising_function("SQL statement \"SELECT 1\""), None);
    }
}
