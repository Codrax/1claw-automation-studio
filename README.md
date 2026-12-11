# 1claw-automation-studio

A visual editor and run monitor for [1Claw](https://1claw.co) Automations. Your workflow spec is drawn as a node graph you can edit, dry-run, trigger and watch step by step, with approvals, re-runs, version diffs and rollbacks in the same window. The same binary is a CLI for scripts and CI.

Stops "edit the JSON in the dashboard, trigger it, refresh the runs page and hope".

![Dry run on the canvas](docs/screenshots/canvas.png)

## What it does

- **Automations list** with trigger type, on/off and the last run result (a ring pulses while one is running or waiting for approval).
- **Canvas.** Each step is a node, laid out in layers: the happy path is a straight spine, a condition's "no" branch goes off to the side, and skip/goto edges get their own lane. Pan, zoom, fit. Nodes are colour coded by what they do (read, write, network, notify, AI, park).
  - click a node to edit it in the side panel: name, the type's fields (from `/step-types`), `on_error` (fail / continue / retry with attempts and backoff), and where a condition goes when false
  - **+ Add step** from the step-type catalog, after the selected node
  - move up/down (Alt+Up/Down), duplicate, delete (Del). Moving or removing steps rewrites `{{steps.N...}}` references so they keep pointing at the same step
- **Checks as you type**: unknown types, missing required fields, duplicate names, references to steps that haven't run yet, loops, bad `on_error`, plain `http://` urls, and a warning when a secret's value is put into a notification.
- **Spec JSON** tab: read-only, highlighted view of the spec, or edit it as text with live validation and *Apply to canvas*.
- **Start from a preset** (`/presets`) or blank.
- **Dry run** the current, unsaved spec: the path lights up on the graph with pulses moving along it, skipped steps fade out, and each step shows its resolved fields, effect, unresolved templates and budget hits. Optional trigger input.
- **Runs.** Trigger now, then follow the run live: nodes light up as steps finish, the running step glows and pulses travel into it. Per step: status, duration, attempts, log lines and output. Cancel a run, re-run from any step, and **approve & resume** a run parked on an `approval_request` (with an optional `{{resume.*}}` payload).
- **Versions.** Every spec version with its note and hash. Pick two and get a step-level diff (added / removed / changed / moved, with field-level old → new). Roll back with a note, or open an old version in the editor.
- **Webhook trigger**: the URL with the token masked, rotate it, and copy the new one (1Claw only returns the token once).
- Light/dark theme and colour picker.

| | |
|---|---|
| ![Approval](docs/screenshots/approval.png) | ![Live run](docs/screenshots/live.png) |
| A run parked on an approval step | Following a run live |
| ![Versions](docs/screenshots/versions.png) | ![Failed](docs/screenshots/failed.png) |
| Step-level diff between v2 and v4 | A failed step with its log, ready to re-run from there |
| ![JSON](docs/screenshots/raw.png) | ![Presets](docs/screenshots/new.png) |
| Editing the raw spec, checked as you type | New automation from a preset |

![Light theme](docs/screenshots/light.png)

*(screenshots use a fake local 1Claw server)*

## CLI

```sh
automation-studio list                                  # automations, trigger, last run, success rate
automation-studio run rotate-stripe-key --follow        # trigger and watch it step by step
automation-studio run github-push-digest --input '{"before":"a1","after":"b2"}'
automation-studio runs rotate-stripe-key                # recent runs
automation-studio dry-run spec.json                     # local checks, then POST /dry-run
automation-studio export rotate-stripe-key > spec.json  # spec + trigger settings
automation-studio apply spec.json --note "retry rotation"   # update it (or create it if it's new)
automation-studio approve rotate-stripe-key <run-id>    # resume a run parked on approval
automation-studio cancel rotate-stripe-key <run-id>
```

`<id>` can be the automation id, its first characters, or its name. `apply` matches by the `id` in the file, then by name; it validates first and prints the step diff (`updated rotate-stripe-key (1 added, 1 changed), spec v5`). `run --follow` exits 0 on success, 1 on failure and keeps waiting while a run is parked. Keys come from `ONECLAW_API_KEY` or the one saved with *Remember me*; `ONECLAW_BASE_URL` points it elsewhere.

Keep `spec.json` in git and run `apply` from CI, and the repo is the source of truth for your automations.

## The spec format

1Claw accepts a bare array of steps or `{"steps": [...]}`; the app keeps whichever shape you have and any keys next to `steps` (like `budget`). A step is `{"type": ..., "name": ..., <fields>, "on_error": {...}}`. The API docs list the step types but not every field, so the field list comes from `GET /v1/automations/step-types` and falls back to a built-in reading of the docs. For conditions the app reads the expression from `if` and the false branch from `else`: `"stop"`, `"continue"`, a step index or name, `{"goto": n}` or `{"skip": n}`.

## 1Claw endpoints it uses

| What | Endpoint |
|---|---|
| sign in | `POST /v1/auth/api-key-token` (or `agent-token` for `ocv_` keys) |
| list / read | `GET /v1/automations`, `GET /v1/automations/{id}` |
| create / save / delete | `POST /v1/automations`, `PATCH /v1/automations/{id}`, `DELETE /v1/automations/{id}` |
| step catalog, presets, agents | `GET /v1/automations/step-types`, `GET /v1/automations/presets`, `GET /v1/agents` |
| dry run | `POST /v1/automations/dry-run` |
| trigger | `POST /v1/automations/{id}/trigger` |
| runs | `GET /v1/automations/{id}/runs`, `GET /v1/automations/{id}/runs/{run}` |
| cancel / approve / re-run | `POST .../runs/{run}/cancel`, `.../resume`, `.../rerun` |
| versions / rollback | `GET /v1/automations/{id}/versions`, `POST .../versions/{v}/rollback` |
| webhook token | `POST /v1/automations/{id}/rotate-webhook-token` |

## Building

```sh
cargo build --release
```

Linux needs `libxkbcommon-dev libgl1-mesa-dev libwayland-dev` for the GUI.

```
src/
  spec.rs    spec model, step catalog, validation, reference-safe reorder (unit tested)
  graph.rs   spec -> nodes/edges, layered layout, edge lanes (unit tested)
  diff.rs    step-level version diff (unit tested)
  run.rs     step_results parsing, per-step state for the canvas (unit tested)
  cli.rs     list / run / runs / dry-run / export / apply / approve / cancel
  canvas.rs  the node graph painter
  app.rs ui.rs  the GUI
  api.rs theme.rs  shared with the other 1claw-* apps
```

Settings live in `~/.config/automation-studio/settings.json` (`0600`); the API key is only stored with *Remember me*.

MIT licensed.
