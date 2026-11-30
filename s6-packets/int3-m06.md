Reasoning effort: medium. Single agent, no subagents.

NEW TASK: move the M06 batch onto the shared Server integration base, then qualify it.
- Branch: claude/happy-davinci-ijz3wy-e2egap-m06
- Current head: befee8c00f746e44535b1d23d2d697dde3b9499e
- New base: claude/happy-davinci-ijz3wy-b5x-int3 at exactly eb57e9ae1e725f3ffeffa2f68b984524bc285f8b. It contains holderwait, g35access, c20cpvp, s04croom, c20bcorpse, i08use, admit, t94boot, current main and staging, and regenerated pins.

1. Set up the branch:
   - git fetch origin claude/happy-davinci-ijz3wy-e2egap-m06 claude/happy-davinci-ijz3wy-b5x-int3
   - check out the branch at befee8c00f746e44535b1d23d2d697dde3b9499e
   - run tools/merge-driver/install.sh
2. Merge: git merge --no-ff eb57e9ae1e725f3ffeffa2f68b984524bc285f8b. Never rebase, reset or force.
   Resolve every conflict by keeping both sides' behaviour:
   - the int3 server/harness changes (holderwait, admission, fixtures, run.sh/provision.py/client_replay.py);
   - your M06 fixes (the row file, its checks, the refusal reporting).
   Two more rules:
   - Where int3 now provides holderwait, drop any staging-specific holderwait workaround in this branch and use int3's.
   - Content pins and derived registries are never edited by hand: run cargo fmt, then tools/merge-driver/regen.sh, then oteryn-world-bundle-compiler pin-refresh . and pin-check.
3. Run these checks:
   - cargo fmt --all -- --check
   - cargo clippy -p oteryn-game-server -p <other touched crates> --all-targets -- -D warnings
   - cargo test -p oteryn-game-server --lib qualification
   - python3 -m pytest tools/qualification/node_boot/test_node_boot_tools.py
4. Commit the merge as blakinio <75369544+blakinio@users.noreply.github.com>. Subject: "Merge b5x-int3 eb57e9ae into the M06 batch". End the message with these trailers:
   Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>
   Claude-Session: https://claude.ai/code/session_01H5hdvQHdD9urMiX2Fn1KLN
   Then git push origin claude/happy-davinci-ijz3wy-e2egap-m06. No force, no other branch, no PR.
5. On the pushed head, run the M06 row twice with fresh stacks, with client replay in the same invocation, once for the full row and once for the client row. Use the same node_boot run.sh / NODE_BOOT_E2E_ONLY procedure you used before for this row.
   Report the ROWS block of each run verbatim:
   - every CHECK line;
   - every SEAM_EVIDENCE status line;
   - the cause= and root= of any FAIL;
   - the replay result.
   A FAIL is evidence: report it. Do not loosen any check to get a PASS.

If the push fails with an auth error, put the complete merge-resolution diff in the reply: git diff eb57e9ae1e725f3ffeffa2f68b984524bc285f8b HEAD, restricted to the files that conflicted, as a plain diff block. Add the tree SHA (git rev-parse HEAD^{tree}).

Never end a turn with only a status. End only after a push plus the ROWS blocks, or after a verbatim hard blocker.
Final reply: the pushed SHA, its parents, the tree SHA, the conflicted files and how each was resolved, the check results, and the 2x2 ROWS blocks.
