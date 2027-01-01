# Orbit benchmark

## Rusting GPU swarm vs Calenso, 1 January 2027

At two substeps, Rusting delivered **6,720 FPS** against **5,142 FPS** for
Calenso. That is 31% more frames per second. Its GPU simulation took 41%
less time. The slowest Rusting run beat the fastest Calenso run at each
matching substep count.

| Substeps per 1/60 s | Rusting FPS | Calenso FPS | Rusting GPU physics | Calenso GPU physics |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 7,766 | 6,150 | 0.0213 ms | 0.0381 ms |
| 2 | 6,720 | 5,142 | 0.0405 ms | 0.0691 ms |
| 4 | 5,479 | 3,851 | 0.0726 ms | 0.1318 ms |

These are medians from six runs per configuration after a discarded
run, rotating the order. The same 10,000-body input, camera, fixed tick,
desktop, fullscreen resolution and Calenso adapter are used in both
comparisons. Each process warms up for 60 frames and measures 1,200.
See [individual measurements](swarm/results.json) and [raw logs](swarm/runs.txt).

Run the new comparison from the repository root with

```sh
benchmarks/orbit/run.sh "$HOME/Code/sandbox/calenso" --swarm
```

This builds the current Rusting working tree in release mode with LTO
disabled and 16 codegen units. Calenso is built from the pinned snapshot.
To run Rusting alone, generate the input and pass its path to the example.

```sh
(cd /tmp && python3 "$OLDPWD/benchmarks/orbit/seed.py")
SUBSTEPS=2 flock /tmp/rusting-gpu.lock target/release/examples/orbit_swarm /tmp/orbit.bin
```

### Scope of the optimization

[GpuSwarm](../../src/rendering/gpu_swarm.rs) is an opt-in engine component
for equal spheres under a fixed central field. The [example](../../src/examples/orbit_swarm.rs)
uses it directly with Rusting's Vulkan window, frame pacer utilities,
render pass and sphere mesh. The general ECS physics and scene renderer
remain unchanged. Use them for mixed shapes, joints or gameplay events.

* The [kernel](../../src/shaders/compute/swarm.comp) uses cells two
  diameters wide. A body's possible contact interval spans only two cells
  per axis. The eight buckets have distinct parity bits. Each body has its
  own link, so hash collisions add candidates without dropping bodies.
* Each substep reads the last snapshot, resolves mutual and planet contacts,
  integrates gravity and writes the next grid alongside the new positions.
  Independent per-axis extrema combine simultaneous corrections. List order
  can vary while positions and velocities stay independent of that order.
* Cubes are axis aligned. The vertex shader generates the three potentially
  visible faces. The example uses flat directional shading and reuses a
  four-frame cycle of command buffers per swapchain image. Each timestamp
  pair is read after its slot's fence signals. A final untimed readback
  checks finite state and reports the last substep's contact count.
* Both paths use sphere colliders. Rusting counts contacts per body.
  Calenso counts pairs and planet hits separately. Calenso additionally
  updates heat and spin and uses different impulse and friction rules.
  Contact counts and trajectories can diverge. FPS includes the different
  rendering and submission costs. This benchmark measures throughput,
  without establishing equal accuracy or cross-device determinism.

## Original general ECS baseline, 1 January 2027

| Configuration | Fullscreen FPS | FPS range | GPU physics per 1/60 s |
| --- | ---: | ---: | ---: |
| RustingEngine Space, four contact rounds | 833 | 827–836 | 0.4873 ms |
| Calenso Swarm, one substep | 6,306 | 6,287–6,323 | 0.0377 ms |
| Calenso Swarm, two substeps (default) | 5,255 | 5,203–5,259 | 0.0684 ms |
| Calenso Swarm, four substeps | 3,920 | 3,907–3,926 | 0.1305 ms |

Calenso's default took 1/7.12 of Rusting's GPU physics time and delivered
6.31× the frame rate in this workload. Even with four substeps Calenso
used 27% of Rusting’s GPU physics time. The comparison covers these two
specific GPU paths. Calenso specializes in spheres around one planet.
Rusting uses its general GPU body and contact system.

Rusting reported a CPU bottleneck in all four trials, with about 1.01 ms
of CPU work and 0.75 ms of GPU work per frame. The two can overlap.
Within GPU physics the largest measured parts were contacts (0.267 ms),
oversized body processing (0.098 ms) and grid construction (0.097 ms).
Those part timers are approximate. See [individual trials](results.json)
and [raw output](logs/).

### Reproduce the original baseline

From RustingEngine on this Linux Wayland workstation, run

```sh
benchmarks/orbit/run.sh "$HOME/Code/sandbox/calenso"
```

The original measurements used the local commit `77b3f55`. If unavailable,
the script prints and uses the public v2.7.0 revision from GitHub or Codeberg.
Those reruns can differ from the original measurements.
It exports the selected RustingEngine snapshot and Calenso `0c8cd47` into a fresh temporary
directory, applies the benchmark adapters there, builds release binaries
and runs them serially under the GPU lock. It leaves the builds, per-run
logs and results.json there. Keep the 1080p monitor focused, leave the
keyboard and mouse alone while it runs and avoid other GPU workloads.
The measurements require the NVIDIA Vulkan ICD at the path in measure.py.

### Baseline workload

* Ryzen 5 7600X, GeForce RTX 3060 12 GB, NVIDIA 620.85.02, Vulkan,
  1920 × 1080 fullscreen, native scale, VSync off. FPS measures frames
  produced by the application. The monitor refreshes at 60 Hz.
* One fixed radius-14 planet at the origin and 10,000 unit cubes with
  radius-0.5 sphere colliders. Both engines test mutual and planet contacts.
  This measures orbital motion with sphere contacts. It does not test box
  stacking or cube face contacts.
* seed.py writes identical little-endian float32 positions and velocities
  for both. The disk spans radii 22–115 with heights ±3. Tangential speeds
  vary from 92% to 108% of circular speed with a little vertical motion.
  Central gravity uses GM 22000 (Rusting Space's 500 × 44), no drag or
  swirl, and restitution 0.62. The camera looks at the origin from
  (0, 125, 200) with a 60° vertical field of view.
* Rusting runs the windowed game runtime with the GPU Space solver, the
  standard scene renderer and one directional light. Shadows, reflections
  and AA are off. Calenso runs the minimal-world asteroid example with a
  cube mesh and no asteroid deformation. Each renderer keeps its own
  shading, scene management, batching and presentation code.
* Each frame advances 1/60 s of simulation. Rusting performs four contact
  rounds and integrates once. Calenso can subdivide the same duration into
  one, two (the example default), or four complete substeps. Four substeps
  repeat integration too. Contact response, friction, spin and the
  trajectories after collisions can differ. These tests compare elapsed
  time for the same starting problem without equating solver accuracy.
* The runner discards one process run per configuration, then rotates the
  start order over four trials. Every process skips 60 frames and times the
  next 1,200. FPS is the reciprocal of mean wall time per frame. GPU physics
  is the median pass duration from Vulkan timestamps, including broad phase
  and solving. The adapters use the engines' own delayed profiler results,
  with ALL_COMMANDS timestamp boundaries. Rusting's built-in benchmark
  samples the latest completed pass, which may repeat if the GPU is behind.
  Calenso's ORBIT line uses instantaneous pass samples. Its stock BENCH
  line includes startup and smoothing, so it is excluded.
* Reported figures are medians across the four trials. See results.json
  for individual measurements. Durations exclude CPU work outside the GPU
  physics pass. End-to-end FPS includes that work.
