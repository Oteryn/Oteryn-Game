-- Staging migration 4118 owns the two-hour parchment reset and its retained wave
-- receipt. Keep the trigger functions private and retain read access to receipts.
REVOKE ALL ON FUNCTION game_parchment_mint_cycle(), game_parchment_removal() FROM PUBLIC;
GRANT SELECT ON game_parchment_removals TO oteryn_game_runtime, oteryn_game_control;
