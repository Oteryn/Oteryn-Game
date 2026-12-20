-- Staging migration 4153 owns torch clocks, receipts and the custody guards.
-- Give the control role the stage lookup without replacing those definitions.
GRANT EXECUTE ON FUNCTION game_torch_stage(text) TO oteryn_game_control;
