# Claude Code instructions

@AGENTS.md

Claude Code reads this file at the start of every session; the repository rules live in
`AGENTS.md` (imported above) and the skills in `.claude/skills/`.

Codex review (owner rule, 2026-11-09; full text in `docs/agents/OWNER_FUNDED_AI_POLICY.md`,
*Owner review rule for every PR*, and `.claude/skills/oteryn-review` §5): every PR gets a
Codex review once on the candidate head before CI (its `-rv` review branch, owner
2026-12-02), over the whole diff, also with the `heavy-tests` label for every content train PR
and every PR with code in a risk class (owner 2026-11-25). Codex models (owner decision
2026-12-15): every Codex run uses `gpt-6.3-astra`. Code writing and work sessions (packets, fix
runs) run at effort low; a review runs at effort low for a simple PR and medium for a complex one
(risk class, content train, diff above about 1500 lines), never high. Each session launches its
tasks from its own chat with `codex-cloud.mjs submit --model gpt-6.3-astra --effort <low|medium>`,
never `codex cloud exec`. All findings of the round are fixed in one push. Review repeats until it
finds no real defect (owner 2026-12-02): every P0/P1 repair goes to the `-rv` branch and gets a
delta-only review of that repair, round after round, until one finds no P0/P1. There is no cap
on rounds. Only the approved SHA goes to the PR, so CI runs once, on fully reviewed code.
Cosmetic or metadata-only repairs get no delta review. P0/P1 are fixed at once; P2/P3 go to the
backlog and never start a round.

Pre-review on the PC (owner decision 2026-12-06): before a lane sends a head for the official
Codex review, it may and should run a read-only pre-review on the Molehill PC with `codex exec -s
read-only` over the PR delta (`gpt-6.3-astra`, effort medium for a risk class, low otherwise), fix what it finds
and rerun its tests. This is an allowed, owner-authorized action. It does not replace the official
Codex Cloud review, is never a receipt and posts nothing to GitHub; the rule "never `codex exec` on
the PC" applies only to the official review.
