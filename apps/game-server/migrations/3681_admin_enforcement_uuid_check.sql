-- The agent writes enforcement rows whose CHECK constraints validate UUID versions.
GRANT EXECUTE ON FUNCTION public.game_character_is_uuid_v7(uuid) TO oteryn_game_admin_agent;
