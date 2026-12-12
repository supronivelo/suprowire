# Codex instructions

## Claude review for implementation work

Every implementation task in this repository stays open until Claude has
reviewed the branch and Codex has addressed the feedback.

1. Follow [CONTRIBUTING.md](CONTRIBUTING.md) and run the relevant checks.
   Commit the task's changes on its branch, leaving unrelated work untouched.
   Verify that the diff from the merge base to `HEAD` covers the intended work.
   Claude can read local commits from a separate worktree. No push is needed.
2. From the originating chat, use the `suprowire:chat` skill to send a review
   request to `chose/sw/claude`. Include the branch name, base and head commit
   IDs, a short summary, and check results. Ask Claude to review that exact
   diff without editing it and reply in the same conversation with findings
   and file locations or explicit confirmation that there are no findings.
3. Wait for the review via [SuproWire's automatic reply](docs/agents.md#continue-after-feedback).
   Keep the send receipt in this chat and report the task as pending while
   waiting. A delivery receipt or an acknowledgment is insufficient. If the
   request is blocked, report the blocker and leave the review pending.
4. Match the reply's sender, `thread_id`, and `previous_message_id` against
   the original send receipt. Follow the skill's `ack_only` procedure once.
   Evaluate each finding against the current code and the user's request.
   Apply relevant fixes, add regression tests for behavior changes, and rerun
   the affected checks. Commit the fixes on the same branch.
5. Summarize the fixes and final check results. Explain any findings you
   declined or left unresolved. Feedback fixes belong to the same task and
   do not automatically start another review cycle.
