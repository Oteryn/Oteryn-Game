//! The quest journey documents in 32 fixed slices. A document belongs to one slice by its
//! file name, so a new document needs no edit here. `OTERYN_QUEST_JOURNEY=<name>` plays one
//! document in `quest_journey_document_selected` and turns the slices off.
use super::TestResult;
use super::quest_journey_runner_fixtures::{run_selected, run_slice};

#[test]
fn quest_journey_document_selected() -> TestResult {
    run_selected()
}

#[test]
fn quest_journey_documents_slice_01() -> TestResult {
    run_slice(0)
}

#[test]
fn quest_journey_documents_slice_02() -> TestResult {
    run_slice(1)
}

#[test]
fn quest_journey_documents_slice_03() -> TestResult {
    run_slice(2)
}

#[test]
fn quest_journey_documents_slice_04() -> TestResult {
    run_slice(3)
}

#[test]
fn quest_journey_documents_slice_05() -> TestResult {
    run_slice(4)
}

#[test]
fn quest_journey_documents_slice_06() -> TestResult {
    run_slice(5)
}

#[test]
fn quest_journey_documents_slice_07() -> TestResult {
    run_slice(6)
}

#[test]
fn quest_journey_documents_slice_08() -> TestResult {
    run_slice(7)
}

#[test]
fn quest_journey_documents_slice_09() -> TestResult {
    run_slice(8)
}

#[test]
fn quest_journey_documents_slice_10() -> TestResult {
    run_slice(9)
}

#[test]
fn quest_journey_documents_slice_11() -> TestResult {
    run_slice(10)
}

#[test]
fn quest_journey_documents_slice_12() -> TestResult {
    run_slice(11)
}

#[test]
fn quest_journey_documents_slice_13() -> TestResult {
    run_slice(12)
}

#[test]
fn quest_journey_documents_slice_14() -> TestResult {
    run_slice(13)
}

#[test]
fn quest_journey_documents_slice_15() -> TestResult {
    run_slice(14)
}

#[test]
fn quest_journey_documents_slice_16() -> TestResult {
    run_slice(15)
}

#[test]
fn quest_journey_documents_slice_17() -> TestResult {
    run_slice(16)
}

#[test]
fn quest_journey_documents_slice_18() -> TestResult {
    run_slice(17)
}

#[test]
fn quest_journey_documents_slice_19() -> TestResult {
    run_slice(18)
}

#[test]
fn quest_journey_documents_slice_20() -> TestResult {
    run_slice(19)
}

#[test]
fn quest_journey_documents_slice_21() -> TestResult {
    run_slice(20)
}

#[test]
fn quest_journey_documents_slice_22() -> TestResult {
    run_slice(21)
}

#[test]
fn quest_journey_documents_slice_23() -> TestResult {
    run_slice(22)
}

#[test]
fn quest_journey_documents_slice_24() -> TestResult {
    run_slice(23)
}

#[test]
fn quest_journey_documents_slice_25() -> TestResult {
    run_slice(24)
}

#[test]
fn quest_journey_documents_slice_26() -> TestResult {
    run_slice(25)
}

#[test]
fn quest_journey_documents_slice_27() -> TestResult {
    run_slice(26)
}

#[test]
fn quest_journey_documents_slice_28() -> TestResult {
    run_slice(27)
}

#[test]
fn quest_journey_documents_slice_29() -> TestResult {
    run_slice(28)
}

#[test]
fn quest_journey_documents_slice_30() -> TestResult {
    run_slice(29)
}

#[test]
fn quest_journey_documents_slice_31() -> TestResult {
    run_slice(30)
}

#[test]
fn quest_journey_documents_slice_32() -> TestResult {
    run_slice(31)
}
