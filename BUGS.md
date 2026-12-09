# W16 Summer 2026

- **NOT FIXED** — `apps/game-server/src/qualification/client_phases/full_row_w16.rs:168`. Expected authored player entry for Maior Domus, Mimar Haffar, Phosphorus, Rakesh Moonfang, and The Moonsnow Magnolia. The existing qualification scenario reports `no-authored-player-entry` after validating the Radiant population. The isolated boss-room fixture bypasses that missing entry. Closing the gap requires BOSSENC-1 encounter admission and world content (`tools/content-schema/native-gameplay/README.md:128`).
