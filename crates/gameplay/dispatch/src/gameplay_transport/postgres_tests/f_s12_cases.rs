//! Keep reports, staff and analyser cases in the same dispatch PostgreSQL shard.
#[path = "f_s12/f_s12_analyser.rs"]
mod f_s12_analyser;
#[path = "f_s12/f_s12_report_limits.rs"]
mod f_s12_report_limits;
#[path = "f_s12/f_s12_report_reconnect.rs"]
mod f_s12_report_reconnect;
#[path = "f_s12/f_s12_report_refusals.rs"]
mod f_s12_report_refusals;
#[path = "f_s12/f_s12_staff.rs"]
mod f_s12_staff;
