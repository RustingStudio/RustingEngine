# RustingEngine

<!--[![CI](https://github.com/RustingStudio/RustingEngine/actions/workflows/ci.yml/badge.svg)](https://github.com/RustingStudio/RustingEngine/actions/workflows/ci.yml)-->

**10,000 GPU cubes orbiting a planet at 2,191 FPS on an RTX 3060.**

RustingEngine is a game engine written in Rust, made for big physics scenes:
thousands of falling, flying and colliding objects that would make most
engines give up long before your graphics card is even busy.

![10,000 cubes orbiting a planet at 2,191 FPS](docs/images/spaceCubes.jpg)

One planet, 10,000 moving cubes, 2,191 FPS at 1920×1080 on an RTX 3060 and a
Ryzen 5 7600X. The GPU was only 35% busy. This is a stress scene made to show
what the engine can do, not a promise that every game runs this fast.

![A black hole eating planets, 60,000 disk particles at 65 FPS](docs/images/BHv1.jpg)

A black hole with a 60,000-particle accretion disk and five planets spiraling
in, at 65 FPS on the same machine. Every particle is a GPU body; one condition
shader of about 25 lines of GLSL adds the gravity and swallows the planets.

## The idea

Most engines move every object on the CPU. That is fine for a few hundred
objects and painful for ten thousand. RustingEngine lets you choose: objects
your game needs to touch every frame stay on the CPU, and the crowd of debris,
particles and swarms lives on the GPU. The engine only tells your game what
matters, like "something entered this area", instead of copying every object
back each frame.

## What you get

- **An editor in the style of Blender and Godot.** Split and resize panels,
  drag in models and images, paint tile levels, preview the game without
  building it.
- **Real physics.** Stacks, rolling balls, ragdoll-like chains, hinges,
  springs, joints that break, water you can float in.
- **Good looking scenes.** Shadows, glass, reflections, fog, bloom and soft
  shadows in corners.
- **Plain Rust for game code.** Simple calls like "move this", "is that key
  held", "what did I hit". Use any Rust library you like.
- **Same result every time.** Record a play session and replay it exactly.
  Great for finding bugs that only happen once.
- **Games you can ship.** Export a ready-to-run game for Linux or Windows.

## Made for AI agents too

Every game in `samples/` was built by an AI agent using only the engine's
command-line tool, without opening the editor. The agent creates the project,
edits the scene, writes the code, plays the game in tests and looks at
screenshots to check its own work. New projects come with a guide that
teaches any agent how to do the same.

## Sample games

| Game            | What it is                                     |
| --------------- | ---------------------------------------------- |
| `sky_hop`       | 2D platformer with moving lifts and coins      |
| `brick_bounce`  | Classic brick breaker                          |
| `snake_trail`   | Snake on a tile map                            |
| `crate_keeper`  | Crate-pushing puzzle                           |
| `lantern_grid`  | Lights-out puzzle played with the mouse        |
| `putt_course`   | Mini golf with a rolling ball                  |
| `core_defense`  | Top-down turret shooter                        |
| `target_range`  | First-person shooting gallery                  |
| `tower_topple`  | Knock block towers down with thrown balls      |
| `hammer_run`    | Third-person obstacle course                   |
| `night_vault`   | Stealth game with patrolling guards            |
| `ember_arena`   | Third-person arena survival                    |
| `forever_bear_booth` | Horror night shift with CCTV monitors     |

## Quick start

You need Rust and a graphics card with Vulkan. Linux and Windows are
supported.

```bash
git clone https://github.com/RustingStudio/RustingEngine.git
cd RustingEngine
./scripts/run_editor.sh
```

Play a sample game:

```bash
cargo run --release --bin rusting -- run samples/sky_hop
```

See the 10,000 cubes for yourself:

```bash
cd testGame
cargo run --release
```

Or the black hole, and a physics stress test (prints ms/frame once a second):

```bash
cargo run --release --features window --example black_hole
cargo run --release --features window --example physics_bench -- falling 50000
```

New here? Start with [Getting started](docs/getting-started.md) and the
[tutorials](docs/README.md). See the [changelog](CHANGELOG.md) for what is new
and the [roadmap](roadmap.md) for what comes next.

## Measured

The fixed render benchmark (`cargo run --release --example render_bench -- eco <baseline.json>`)
renders 600 frames offscreen at 1920x1080: 40 PBR pillars, 1,000 falling GPU
physics bodies, a shadowed sun and 24 point lights. From
[benchmarks/README.md](benchmarks/README.md), v2.5.7, RTX 3060, driver
615.78.08, Ryzen 5 7600X, CachyOS, release build, 95th percentiles:

| Quality | Frame | CPU | GPU | Draws | Triangles |
|---|---:|---:|---:|---:|---:|
| Eco | 4.5 ms | 0.55 ms | 3.8 ms | 13 | 142,768 |
| High | 6.1 ms | 0.68 ms | 4.8 ms | 23 | 239,648 |

The runner waits for each frame, so frame time is CPU plus GPU with no
overlap. The same tool fails a change that grows any time by more than 10%
and 0.5 ms, or any work counter by more than 10%.

## How it is built

```text
winit input
  -> FixedUpdate -> Update -> PostUpdate   (Bevy ECS; ECS owns every entity)
  -> RenderExtract                          (the only bridge from gameplay to rendering)
  -> prepare changed assets and dirty instance ranges
  -> Vulkan: physics compute -> culling -> shadows -> scene -> egui -> present
```

- **Hybrid physics.** CPU bodies for what game code touches every frame;
  GPU compute bodies for crowds, debris and particles. The GPU sends back
  events ("this entered that area"), not every transform.
- **Condition shaders.** A few lines of GLSL can add forces or remove
  bodies on the GPU (the black-hole demo is one).
- **Games are normal Cargo projects.** Scenes are reviewable JSON
  (`.rscene`), cooked to a binary format for release. The editor never
  rewrites your Rust code.
- **Deterministic replay.** Record a session and replay it exactly; the limits are in [docs/determinism.md](docs/determinism.md).

The layer plan is in [architecture.md](architecture.md); today only
`rusting-core` is split out as its own crate.

## Status and limits

- Tested on Linux with an NVIDIA RTX 3060. Windows is a supported export
  target, but the benchmarks have not been run on Windows, AMD GPUs or
  integrated graphics yet.
- macOS and Android are planned; web, iOS and consoles are not before 1.0
  ([docs/platforms.md](docs/platforms.md)).
- A release build uses fat LTO: the first `cargo build --release --bin rusting`
  took about 7 minutes on a Ryzen 5 7600X (checked from a fresh clone on
  2026-12-03).

## Contributing

Bug reports, profiling results, documentation fixes, and focused pull requests
are welcome. Please read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a PR.
Performance changes should include the scene, hardware, resolution, build mode,
and before/after measurements so results can be reproduced.

## License

RustingEngine uses the [Rusting Engine License 1.0](LICENSE.md). Games and other
created works may be commercial. Redistribution of the engine is subject to the
license terms and attribution requirements.
