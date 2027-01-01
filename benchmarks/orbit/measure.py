"""Run from the temporary build root under the shared GPU lock."""
import json
import os
from pathlib import Path
import re
from statistics import median
import subprocess
import sys

os.environ["VK_DRIVER_FILES"] = "/usr/share/vulkan/icd.d/nvidia_icd.json"
os.environ["SDL_VIDEO_DRIVER"] = "wayland"
os.environ.pop("DISPLAY", None)
os.environ["RUSTING_BENCH_FRAMES"] = "1200"
os.environ.pop("RUSTING_PERF", None)
os.environ.pop("RUSTING_SCENE_PATH", None)


def measure(name, iteration):
    rust = name == "rusting"
    command = (["target/release/examples/orbit"] if rust else [
        "build/calenso_asteroids", "--count", "10000", "--substeps", name[-1],
        "--frames", "1260", "--width", "1920", "--height", "1080",
        "--no-hud", "--no-validation",
    ])
    swarm = name.startswith("swarm")
    if swarm:
        command = [sys.argv[1], str(Path("orbit.bin").resolve())]
    log = Path(f"{iteration}-{name}.log")
    with log.open("w") as out:
        subprocess.run(command, cwd="rusting" if rust else "calenso",
                       env={**os.environ, "SUBSTEPS": name[-1]},
                       stdout=out, stderr=subprocess.STDOUT, check=True, timeout=90)
    data = log.read_text()
    if rust:
        assert "GPU bodies 10001" in data and "fullscreen true" in data, log
        assert "width: 1920, height: 1080" in data, log
        summary = json.loads(data.split("[rusting] bench ")[1].splitlines()[0])
        assert summary["frames"] == 1200
        fps = 1000 / summary["mean_ms"]
        physics = summary["passes_p50_ms"]["Physics"]
    else:
        assert "bodies=10000" in data and "[ERROR]" not in data, log
        if swarm:
            assert f"substeps={name[-1]} fullscreen=true" in data, log
            assert "Present mode Immediate" in data, log
            assert re.search(r"contacts=[1-9]\d*", data), log
        else:
            assert "cell_overflows=0" in data and "Present mode 0" in data, log
        match = re.search(r"ORBIT 1920x1080 frames=1200 seconds=([\d.]+) physics_ms=([\d.]+)", data)
        assert match, log
        fps = 1200 / float(match[1])
        physics = float(match[2])
    assert physics > 0
    print(iteration, name, round(fps, 1), round(physics, 6), flush=True)
    return dict(fps=fps, physics_ms=physics)


names = ["rusting", "calenso1", "calenso2", "calenso4"]
if len(sys.argv) > 1:
    names = [f"{engine}{n}" for n in (1, 2, 4) for engine in ("swarm", "calenso")]
results = {name: [] for name in names}
# One discarded run per configuration, then rotate who runs first.
for i in range(len(names) + 1):
    for name in names[i:] + names[:i]:
        sample = measure(name, i)
        if i:
            results[name].append(sample)
for name, samples in results.items():
    print(name, {k: median(s[k] for s in samples) for k in samples[0]})
Path("results.json").write_text(json.dumps(results, indent=2) + "\n")
