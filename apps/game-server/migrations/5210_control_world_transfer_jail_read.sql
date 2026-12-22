-- The offline placement executor runs the World transfer check as the control
-- role. The check reads Jail state since 4132, which granted its reader to the
-- runtime role only, so every offline World placement failed. The control role
-- already reads the tables behind both functions.
GRANT EXECUTE ON FUNCTION game_platform_enforcement_jail_active(UUID, UUID, BIGINT),
    game_platform_enforcement_now_ms() TO oteryn_game_control;
