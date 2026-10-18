# Multi-client scenarios: design

Date: 2026-10-18. Status: proposed design, not implemented (Hearthblock
friction F10).

## Goal

One `rusting test` scenario drives a host and one or more clients of the
same game, so a networked feature (two players open the same chest, a late
joiner sees placed blocks, a client's input reaches the host) is checked
without a screen and without a person at a second machine.

Today a scenario runs one `App`. A game can still test its net code by
opening `NetSession::loopback(n)` itself inside that one app, but the steps
then reach only the host's world, and the game carries test-only wiring.

## Proposed format

```json
{
  "name": "late_joiner_sees_blocks",
  "clients": 1,
  "ticks": 300,
  "steps": [
    { "tick": 10, "key": "KeyW" },
    { "tick": 10, "client": 0, "key": "KeyS" },
    { "tick": 120, "client": 0, "expect": { "entity": "Block_3", "path": "/transform/position/1", "equals": 2.0, "tolerance": 0.5 } },
    { "tick": 120, "report": ["counter:players"] }
  ]
}
```

- `"clients": N` (default 0) starts N clients next to the host.
- Every step takes an optional `"client": i`. Without it the step targets
  the host, so every scenario written today keeps its meaning.
- Each result carries `client` when it came from a client.

## Architecture

- **In one process, over loopback.** The runner builds N + 1 `App`s from the
  same game plugin and joins them with `NetSession::loopback(N)`. No ports,
  no threads, no socket timing, so the run stays deterministic.
- **Lockstep.** Each fixed tick advances the host, then clients 0 to N - 1,
  in that order. Inputs for a tick apply to each app before its update;
  checks run after all apps have updated.
- **Giving the game its session.** The runner inserts the role and the
  session as a resource (for example `ScenarioNet { role, session }`)
  before the game's startup systems run. A game that opens its own session
  reads this resource first and uses it when present.
- **Host-only features.** Screenshots, audio capture, perf budgets and the
  state hash stay on the host in the first version.

## Why it is not built yet

- `run_scenario(app, scenario, base)` is written against one `&mut App`.
  Input queues, pending `within`/`until` checks, quit handling and the
  report live in its locals. They must move into a per-app state struct,
  which touches most of that function's 750 lines.
- Two globals are process-wide: the stall watchdog's `TICKS_FINISHED`
  counter and the network clock pin (`net::pin_clock`). Both need a
  per-app owner or must count only the host.
- The game needs the `ScenarioNet` hook above. Hearthblock and the
  templates open sessions themselves today.
- Lag and loss tests need per-link `simulate` settings on loopback
  sessions (Hearthblock friction F14).

## Rejected alternative

Run N + 1 processes from the CLI, each with an environment variable for
its role and port, and a tick barrier over pipes. This reuses the
one-app runner unchanged, but real sockets make timing nondeterministic,
every process loads the game (slow for heavy games in debug builds), and
results from several reports must be merged.

## Workaround until then

Open `NetSession::loopback(n)` inside the game when a counter, set by a
scenario `set` step, asks for it, drive the clients' sessions from a game
system, and check the host's world with ordinary `expect` and `report` steps.
