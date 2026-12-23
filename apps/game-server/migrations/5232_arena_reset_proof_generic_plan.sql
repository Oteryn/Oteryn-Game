-- The deferred arena retirement proof runs three times for every retired item
-- (item change, custody removal, receipt), so a full player body calls it 1506
-- times at COMMIT. PostgreSQL planned its one large condition again on every
-- call, because a plan for known values looked cheaper than the generic
-- one: about 1 ms of planning for 0.1 ms of proof. That exhausted the pass.
-- Reuse one plan per connection. The proof body, its predicates, its grants
-- and the number of times it runs stay as they are; no result is remembered.
-- Every predicate has an index. Refuse sequential scans inside this function,
-- so a plan made while a custody table was small stays cheap when it grows.
-- Both settings are idempotent and leave the function source unchanged.
ALTER FUNCTION game_arena_reset_item_proven(uuid)
    SET plan_cache_mode = force_generic_plan
    SET enable_seqscan = off;
