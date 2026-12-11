use super::*;
const SQL: &str = "SELECT character_id, name, level FROM admin_read.sql_characters";

#[test]
fn sql_guard_fuzzes_token_separators_case_and_statement_boundaries() {
    let mut state: u32 = 77;
    for _ in 0..2_048 {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let limit = (state % u32::from(MAX_ROWS)) + 1;
        let separator = [" ", "\n", "\r\n", "\t"][(state >> 16) as usize % 4];
        let projection = PROJECTION.join(separator);
        let sql = format!("{projection}{separator}ORDER BY character_id LIMIT {limit}");
        let sql = if state.is_multiple_of(2) {
            sql.to_ascii_uppercase()
        } else {
            sql
        };
        assert_eq!(guard(&sql), Ok(Some(limit as u16)));

        let offset = state as usize % (sql.len() + 1);
        for token in [";", "\0", "--", "/* */", "'", "\"", "é", "\u{200b}", "$1"] {
            let mut mutated = sql.clone();
            mutated.insert_str(offset, token);
            assert_eq!(guard(&mutated), Err(E::AdmInvalidParams), "{mutated:?}");
        }
    }
    assert_eq!(guard(SQL), Ok(None));
    assert_eq!(
        guard(&format!("{SQL} LIMIT 5001")),
        Err(E::AdmLimitExceeded)
    );
    assert_eq!(
        guard(&format!("{SQL} LIMIT 999999999999")),
        Err(E::AdmLimitExceeded)
    );
}
