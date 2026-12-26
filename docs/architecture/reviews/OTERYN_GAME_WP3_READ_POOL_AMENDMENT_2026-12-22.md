# Oteryn Game — WP3 read pool amendment

- Amendment ID: `WP3_READ_POOL/v1`
- Date: 2026-12-22
- Status: **CANDIDATE.** The owner approved a read pool, several write connections and a new
  memory budget on 2026-12-22 (decision 6 of
  `OTERYN_GAME_PARALLEL_DURABILITY_DESIGN_2026-12-22.md`, chapter 9). This text records what
  stage 2 of that design uses of it; it is accepted with the change that contains it.
- Amends: `WP3-V2-ROOT-OWNED-BOUNDED-PGPOOL-V1`

## 1. What changes

A durability root may open a bounded number of **read connections** beside its one write holder.
The decision's `max_connections = 1` and `min_connections = 0`, its single `R`/`T` generation, its
fence and its recovery now describe the write holder only.

| | Write holder | Read connections |
|---|---|---|
| Number | 1 | `database.read_connections`, default 6, at most 32, 0 turns them off |
| Opened | by root maintenance | on first use |
| Transaction | as before | `REPEATABLE READ READ ONLY`; the session default is read-only as well |
| Transport and authentication policy | as before | the same options as the holder |
| Budget | 12 MiB root ledger, unchanged | a separate ledger, section 2 |

A pooled read decides no write. It takes no row, table or advisory lock. A write proves its own
facts again under its own locks.

A pooled read is refused as busy while the holder is not established, or while the outcome of a
write of this node is not known: the pass was cancelled, ran past its deadline, or lost the answer
to its COMMIT. It is served again when that holder came back idle or was replaced under the slot
fence. Without this rule a read on another connection could show the state before a write that did
commit.

## 2. Memory

`I + max(R, T) + Q + A <= 12 MiB` stays the bound of the write holder. The read connections have
one ledger of their own per root:

```text
read ledger <= read_connections x 12 MiB
```

12 MiB for each connection is an upper bound and not a measurement: it is what the decision gives
a root with one connection. It is a limit on what may be charged, and nothing is reserved in
advance. With the default of 6 the limit is 72 MiB. The amount for each connection is to be
lowered once it was measured under load.

## 3. What stays

One write connection. The holder's fence, recovery and deadlines. The TLS, authentication and
hostile-input rules, for every connection. The separate receipt-publisher connection. Several write
connections are stage 5 of the design and need their own amendment.

## 4. Way back

`read_connections = 0` sends every read through the write holder again. No stored data changes.
