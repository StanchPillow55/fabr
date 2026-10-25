# Sponsor evidence

Recorded on branch `sponsor-wiring` at base `8aa9033`. Nothing was published, tagged, or pushed.

Labels mean three different things:

- **Adapter working** — a standalone authenticated call to the provider succeeded in this port.
- **FABR integrated** — the tool runs through the task lifecycle: plan, approval, and execution.
- **Track qualified** — the judging requirements for that sponsor are met.

A copied note from another branch is not a new proof. Credentials were not re-probed on this branch, so this file does not say which keys are present or missing.

## Matrix

| Sponsor | Adapter working | FABR integrated | Track qualified | What this branch actually did |
| --- | --- | --- | --- | --- |
| Anthropic | not re-probed | already the model client on main; not re-proven here | no | Plan and execute prompts list tool names, schemas, and enabled/disabled. They do not receive secret values. |
| Microsoft | not re-probed | no | no | No Microsoft client was added. |
| Moss | not re-probed | no | no | `moss_upload` stays not executable. Local recall, propose, confirm, and delete use the learned file and do not call Moss. |
| Fo | not re-probed | no | no | `https://mcp.api.wajo.ai/fo` is only a candidate. Authenticated `tools/list` was not completed. The allowlist is empty. `fo_action` is not executable. |
| Cartesia | not re-probed | no | no | Title helpers only. No speech UI and no Cartesia HTTP call from the task lifecycle. |
| Apify | not re-probed | no | no | Catalog descriptor only. Not executable. |
| Bright Data | not re-probed | yes, eligibility unverified | no | Lifecycle test plans a public search, waits for approval, requires `external_action` plus the bound query, then writes `research.md`. The test transport is a stand-in MCP, not the official server. The ignored live test was not run. |
| Visa | not re-probed | no | no | Skipped. Not executable. |
| Nessie | not re-probed | no | no | No sandbox call through the task lifecycle. Not executable. |
| Figma | not re-probed | no | no | No client and no slides. |

## Bright Data

`search_waits_for_approval_then_records_public_sources` in `crates/fabr-agent/tests/bright_data.rs` is the FABR integration proof on this branch. A missing token leaves search and extract disabled. `local_write_still_runs_without_bright_data` still writes `greet.txt`. Search and extract refuse login, paywall, private hosts, and personal-data queries before a request. The token is not written into the plan prompt, the task log, or `research.md`.

`docs/brightdata-live.md` is an older capture. It was not regenerated here.

## Approval and UNKNOWN

Bound actions (tool, canonical params, destination, effect, grant class) enter `approval_digest` only when the list is non-empty. A schema-5 record with an empty list keeps the previous digest. An approval with no bound sponsor action does not run `bright_data_search`. An approval bound to one extract URL does not run a different URL. An `fo_action` bound to one destination does not cover another destination.

A timed-out external intent is logged as `UNKNOWN`, is not replayed, does not call the model again, and does not produce a pass verdict. Later tools in that batch do not run.

## Left untouched

Release versions, `app/src/App.svelte`, `app/src-tauri/src/agent.rs`, `crates/fabr-agent/src/runner`, and the main pipeline tests were not replaced. The GUI serializer does not yet round-trip `bound_actions`; a GUI rewrite of a sponsor task can drop them. That file was left unchanged.
