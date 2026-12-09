// Keep the M01 cases together in the dispatch PostgreSQL shard.
#[path = "f_m01_cases/f_m01_parity.rs"]
mod f_m01_parity;
#[path = "f_m01_cases/f_m01_refusals.rs"]
mod f_m01_refusals;
#[path = "f_m01_cases/f_m01_resume.rs"]
mod f_m01_resume;
