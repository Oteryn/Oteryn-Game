-- The Platform channel seed creates the row. Supply the display-only fields
-- from its client-directory migration for this lane's normal, Optional PvP channel.
UPDATE game_channels
SET directory_name = 'Entry',
    directory_pvp_type = 'OPTIONAL_PVP',
    directory_region = 'local'
WHERE world_id = :'world'::uuid
  AND channel_id = :'channel'::uuid
RETURNING 1;
