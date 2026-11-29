# Deliberate deviations from Tibia Global

The project owner keeps this register. Parity follows the owner's source order (2026-11-29): first tibia.com Global, including the Global client captures in `docs/reference/parity/evidence/2026-11-15-global-client/`, then TibiaWiki, then Crystal `201189f8` and Canary. An Oteryn value is used only where no source exists.

The rows below are deliberate exceptions the owner has decided. They are final:

- Do not reopen, re-audit or change a listed row.
- Do not ask the owner about a listed row again.
- Do not open a parity task to move a listed row toward Global.

If a source or an audit row disagrees with this register, the register wins. Close the row with a link here.

Before you raise a parity question to the owner, check this file and the second table below. A new owner decision to keep Oteryn behaviour, or to follow Global over an older Oteryn document, gets a row here in the same change that records it.

## Oteryn keeps its own rule (differs from Global)

| Area | Oteryn rule (stays) | Global differs | Owner decision |
|---|---|---|---|
| Death penalty | D58/D59: experience loss by level threshold, no skill loss | percentage loss of XP, skills and mana, reduced by blessings | 2026-11-29 (b46 cmb-056): "zostaw u nas, to jest nasza decyzja" |
| Bank | BANK-0: gold is shared by the account on a world | balance per character, with transfers | 2026-11-29 (b46 soc-044), same words |
| Prey timers | PREY-DIFF: a separate timer for each chosen creature | time is consumed in combat across slots (Crystal, TibiaWiki BR) | 2026-11-29 (b46 prg-006): "zostaw nasza wersje" |
| Houses | HOUSE-OWN-0 / EXP-HOUSES-01:64: one house per account on a world | up to 3 houses per account | 2026-11-29 (b46 soc-051): "ustalilismy ze dom ma byc na konto i to jeden" |
| Daily reward | 30-day cycle | 7-day cycle | 2026-11-14: "dlatego wlasnie chcialem cos na 30 dni a nie 7 jak w global" |

## Older Oteryn documents superseded in favour of Global

These rows follow Global. Each older document gets a one-line amendment that cites the decision, in the change that implements it.

| Area | Superseded | Now | Owner decision |
|---|---|---|---|
| House after Premium lapse | EXP-HOUSES-01 §10.1 | forfeited at the next server save, after any transfer due at that save | 2026-11-29: "tak, uchylamy, dom przepada jak w global" |
| Armed melee damage | decision #7 (TibiaTools curve, uniform draw) | Crystal formula and truncated normal draw; values pinned by the Global client captures win | 2026-11-29 (b46 cmb-001/002) |
| World Chat | free low-level access | free accounts need level 20 (Global) | 2026-11-29 (b46 soc-034) |
