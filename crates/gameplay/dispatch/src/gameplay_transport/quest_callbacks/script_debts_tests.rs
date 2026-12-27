use super::*;
use crate::gameplay_transport::actor_spell::tests::runtime_with_player;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const ROW: &str = "oteryn:quest-callback/test/lever";

fn owed(debt: Debt, command: u64) -> Result<Owed, String> {
    let (_, actor, session) = runtime_with_player(0x75);
    let id = CommandId::new(command).map_err(|error| format!("{error:?}"))?;
    Ok(Owed {
        debt,
        actor,
        session,
        command: CommandRef::new(session, id),
        due_us: 0,
    })
}

fn credit(row: &str) -> Debt {
    Debt::Credit {
        callback: row.to_owned(),
        wearing: &[],
    }
}

fn first_key(debts: &ScriptDebts, session: GameSessionId) -> Result<DebtKey, &'static str> {
    debts.of(session).next().map(|(key, _)| *key).ok_or("debt")
}

#[test]
fn no_number_of_tries_ends_a_debt() -> TestResult {
    let mut debts = ScriptDebts::default();
    let owed = owed(credit(ROW), 1)?;
    debts.owe(owed.clone());
    let key = first_key(&debts, owed.session)?;
    for _ in 1..QUICK_TRIES {
        debts.put_off(key, Payment::Later, 0);
        assert_eq!(debts.next_due_us(), Some(SECOND_US));
    }
    for _ in 0..1_000 {
        debts.put_off(key, Payment::Later, 0);
        assert_eq!(debts.next_due_us(), Some(SLOW_US));
    }
    assert!(debts.due(SLOW_US - 1, 1).is_empty());
    assert_eq!(debts.due(SLOW_US, 1), [key]);
    for _ in 0..1_000 {
        assert!(debts.holds_end(key), "an end waits for a credit");
    }
    debts.close(key);
    assert_eq!((debts.len(), debts.next_due_us()), (0, None));
    Ok(())
}

#[test]
fn one_receipt_is_one_debt() -> TestResult {
    let mut debts = ScriptDebts::default();
    debts.owe(owed(credit(ROW), 1)?);
    debts.owe(owed(credit(ROW), 1)?);
    assert_eq!(debts.len(), 1);
    debts.owe(owed(credit(ROW), 2)?);
    debts.owe(owed(credit("oteryn:quest-callback/test/other"), 1)?);
    debts.owe(owed(Debt::Exchange("a", "b"), 1)?);
    debts.owe(owed(Debt::Exchange("a", "c"), 1)?);
    assert_eq!(debts.len(), 5);
    assert_eq!(debts.debtors().len(), 1);
    Ok(())
}

#[test]
fn one_payer_has_a_debt_and_a_lost_answer_is_remembered() -> TestResult {
    let mut debts = ScriptDebts::default();
    let owed = owed(credit(ROW), 1)?;
    debts.owe(owed.clone());
    let key = first_key(&debts, owed.session)?;
    let Lease::Yours { tried, payer, .. } = debts.lease(key, 0) else {
        return Err("lease".into());
    };
    assert!(!tried);
    assert!(matches!(debts.lease(key, 5), Lease::Busy));
    assert_eq!(debts.next_due_us(), Some(5 + SECOND_US), "no busy loop");
    debts.start(key);
    debts.put_off(key, Payment::Later, 0);
    drop(payer);
    assert!(matches!(
        debts.lease(key, 0),
        Lease::Yours { tried: true, .. }
    ));
    // A refusal proves that nothing was written.
    debts.put_off(key, Payment::Refused, 0);
    assert!(matches!(
        debts.lease(key, 0),
        Lease::Yours { tried: false, .. }
    ));
    debts.close(key);
    assert!(matches!(debts.lease(key, 0), Lease::Gone));
    Ok(())
}

#[test]
fn the_named_item_stays_until_a_try_proves_that_nothing_changed() -> TestResult {
    let mut debts = ScriptDebts::default();
    let owed = owed(Debt::Drop(&[]), 1)?;
    debts.owe(owed.clone());
    let key = first_key(&debts, owed.session)?;
    let named = |debts: &mut ScriptDebts| match debts.lease(key, 0) {
        Lease::Yours { item, .. } => Ok(item),
        _ => Err("lease"),
    };
    assert_eq!(named(&mut debts)?, None);
    debts.name_item(key, Some([7; 16]));
    debts.put_off(key, Payment::Later, 0);
    debts.owe(owed);
    assert_eq!(debts.len(), 1, "the named item makes no second debt");
    assert_eq!(named(&mut debts)?, Some([7; 16]), "its answer may be lost");
    debts.name_item(key, None);
    assert_eq!(named(&mut debts)?, None);
    Ok(())
}

#[test]
fn a_worn_item_holds_an_end_for_a_bounded_time() -> TestResult {
    let mut debts = ScriptDebts::default();
    let owed = owed(Debt::Exchange("a", "b"), 1)?;
    debts.owe(owed.clone());
    let key = first_key(&debts, owed.session)?;
    for _ in 1..ITEM_TRIES_AT_END {
        assert!(debts.holds_end(key));
    }
    assert!(!debts.holds_end(key));
    assert_eq!(debts.len(), 1, "it stays owed while the session lives");
    Ok(())
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// As a script that credits this player.
    pub(in crate::gameplay_transport) fn owe_credit_for_test(
        &self,
        (actor, session): (ExactActorRef, GameSessionId),
        command: CommandRef,
        row: &str,
    ) {
        self.with_script_debts(|debts| {
            debts.owe(Owed {
                debt: credit(row),
                actor,
                session,
                command,
                due_us: 0,
            });
        });
    }
}
