use super::{
    AdmittedSession, CommandStatus, ComposedFreshAdmission, HOUSE, TestResult, exchange, id, wire,
};

pub(super) fn bytes(out: &mut Vec<u8>, tag: u8, value: &[u8]) {
    out.push(tag << 3 | 2);
    let mut n = value.len();
    while n >= 128 {
        out.push(n as u8 | 128);
        n >>= 7;
    }
    out.push(n as u8);
    out.extend_from_slice(value);
}
pub(super) fn bid(maximum: u64) -> Vec<u8> {
    let mut amount = vec![8];
    let mut n = maximum;
    while n >= 128 {
        amount.push(n as u8 | 128);
        n >>= 7;
    }
    amount.push(n as u8);
    let mut body = Vec::new();
    bytes(&mut body, 1, &amount);
    let mut target = Vec::new();
    bytes(&mut target, 1, &id(42));
    bytes(&mut target, 2, HOUSE.as_bytes());
    bytes(&mut body, 8, &target);
    body
}
pub(super) async fn house(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    s: &mut AdmittedSession,
    maximum: u64,
    disposition: wire::HouseDisposition,
) -> TestResult {
    let command = s.continuity.next_command_id;
    assert_eq!(
        exchange(owner, s, command, 56, &bid(maximum)).await?,
        (
            CommandStatus::Accepted,
            wire::encode_house_result(disposition, 0)
        ),
        "house bid {maximum}, command {command}"
    );
    Ok(())
}
