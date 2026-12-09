# P20 defects

- `crates/gameplay/durability/src/durability/promotion_purchase.rs:19` at the task base. Enpa Rudra should refuse a Knight and leave the five crystal coins untouched. The wire returned “You are now promoted.” PostgreSQL recorded one promotion, one fee burn and a 20,000 gp receipt, leaving three crystal coins. Fix commit `878fc61da09a1a37b4c073eb78b1c48b20f9990c`.
