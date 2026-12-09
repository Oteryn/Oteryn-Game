//! P19 population, generation fences, and durable fiendish rewards.
//! Keep the scenarios in the same dispatch PostgreSQL shard.
#[path = "f_p19_dispatch/f_p19_fiendish_connection.rs"]
mod f_p19_fiendish_connection;
#[path = "f_p19_dispatch/f_p19_population.rs"]
mod f_p19_population;
#[path = "f_p19_dispatch/f_p19_stale_generation.rs"]
mod f_p19_stale_generation;
