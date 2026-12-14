CLIENT RULES (coordinator retro, 2026-12-06):
- The client never infers server truth (no clock heuristics, no before/after snapshots). Use a server-confirmed field. If there is none, that is a contract change: STOP, change nothing, and reply "CONTRACT NEEDED" with the reply type, its file:line and the field needed.
- Status text is always derived at render time from live request state (pending / refused(request_id) / ok) plus local validation. It is never stored as a feedback string.
