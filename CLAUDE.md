# Claude Code instructions

@AGENTS.md

Claude Code reads this file at the start of every session. The repository rules live in
`AGENTS.md` (imported above) and the skills in `.claude/skills/`. Keep rules there, not here.

Reviews: `AGENTS.md`, *Review guidelines*. Models, effort and launch commands:
`docs/agents/OWNER_FUNDED_AI_POLICY.md`, *Owner review rule for every PR*, and
`.claude/skills/oteryn-review` §5. Codex code writing:
`.claude/skills/oteryn-waves/references/delegation.md`.

Pre-review on the PC (owner decision 2026-12-06): before a lane sends a head for the official
Codex review, it may and should run a read-only `codex exec -s read-only` over the PR delta on the
Molehill PC, with the official review model at effort medium for a risk class and low otherwise, fix what it finds and rerun the
affected tests. It does not replace the official review, is never a receipt and posts nothing to
GitHub. "Never `codex exec` on the PC" applies only to the official review.
