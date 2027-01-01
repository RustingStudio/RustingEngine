#!/usr/bin/env bash
# Build from immutable snapshots so neither working tree needs to be clean.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(git -C "$here" rev-parse --show-toplevel)
calenso=${1:-"$HOME/Code/sandbox/calenso"}
work=$(mktemp -d)
echo "Build and logs in $work"
mkdir "$work/rusting" "$work/calenso"
if [[ ${2:-} != --swarm ]]; then
    # Prefer the measured local baseline, then either public v2.7.0 snapshot.
    for rev in 77b3f557b16bc8b9d6c1103d4cfb478c25780e23 \
               4ab17b7cf7e4ff45a7430c91bd0e438bc2ce0f26 \
               4068b74be8197bd1e18a379cac85303c91e1ba83; do
        if git -C "$root" cat-file -e "$rev^{commit}" 2>/dev/null; then
            break
        fi
    done
    echo "Rusting baseline revision $rev"
    git -C "$root" archive "$rev" | tar -x -C "$work/rusting"
fi
git -C "$calenso" archive 0c8cd4787629a34adce98dc5e49f44b67c60a87a | tar -x -C "$work/calenso"
cd "$work"
python3 "$here/seed.py"
(
    cd calenso
    patch -p1 < "$here/calenso.patch"
    make -j5 asteroids
)
if [[ ${2:-} == --swarm ]]; then
    (cd "$root" && CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 \
        cargo build --locked --release --no-default-features --features window --example orbit_swarm -j7)
    exec flock /tmp/rusting-gpu.lock python3 "$here/measure.py" "$root/target/release/examples/orbit_swarm"
fi
(
    cd rusting
    patch -p1 < "$here/rusting.patch"
    mkdir -p examples
    cp "$here/orbit.rs" examples/
    cargo build --locked --release --no-default-features --features window --example orbit -j6
)
flock /tmp/rusting-gpu.lock python3 "$here/measure.py"
