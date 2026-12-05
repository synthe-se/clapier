# The burrow's everyday recipes; `just` alone lists them.

default:
    @just --list

# The web app (embedded into the server at build time)
web:
    cd web && bun install && bun run build

# Build the web app, then the server workspace, release profile
build: web
    cargo build --release

# Exactly what CI checks: format, lints, tests, the web app's checks and tests
check: sqlx-check
    cargo fmt --check
    cargo clippy --all-targets -- -D warnings
    cargo test
    cd web && bun run check && bun run test

# The web app with hot reload on :5173, against a running burrow (CLAPIER=http://pi to look at the Pi's)
web-dev:
    cd web && bun run dev

# The "Wake a rabbit" page in a real Chrome, against this clapier and a stand-in rabbit
# (just wake-e2e lapin-0.1.sim; add `refuse` to have the rabbit refuse the file)
wake-e2e sim *mode: build
    cd web && bun scripts/wake.e2e.ts ../target/release/clapier "{{sim}}" {{mode}}

# A rabbit's services (sleep, weather, voice) in a real Chrome, against this clapier, a stand-in
# rabbit and a stand-in Open-Meteo (PIPER=… VOICES=… for the voice too; lame on the PATH)
services-e2e: build
    cd web && bun scripts/services.e2e.ts ../target/release/clapier

# The landing in a real Chrome, signed out: 390 and 1440 px, light and dark, fr and en (AXE=axe.min.js runs axe-core)
landing-shots out="target/landing-shots": build
    cd web && bun scripts/landing.shots.ts ../target/release/clapier "../{{out}}"

# The picture a shared link shows: web/og/og.svg rendered by Chrome to web/public/og.png
og:
    cd web && bun scripts/og.ts

# Licenses, advisories and dependency sources
deny:
    cargo deny check

# Supply-chain audits: every dependency audited or knowingly exempted
vet:
    cargo vet

# The garenne golden-frame suite in the simulator
garenne-test:
    ./garenne/build.sh test

# Device build of the rabbit's bytecode -> garenne/build/garenne.bin
garenne:
    ./garenne/build.sh

# Deploy garenne into a rabbit's burrow (mac like 00:19:db:9c:28:15)
deploy mac:
    ./scripts/deploy-garenne.sh --rabbit {{mac}}

# Serve the local overlay on :8080 (no root needed) for a quick look
serve: web
    cargo run --release -p clapier -- --bind 0.0.0.0:8080 --overlay garenne/overlay

# Cross-build for the Raspberry Pi 1 and deploy it there (PI_HOST=root@192.168.1.103)
pi:
    ./scripts/build-rpi1.sh
    ./scripts/deploy-pi.sh

# Cut a release: clean tree, bump, tag, push; CI builds and publishes
release version:
    #!/usr/bin/env bash
    set -euo pipefail
    test -z "$(git status --porcelain)" || { echo "working tree not clean" >&2; exit 1; }
    grep -q '^## \[Unreleased\]' CHANGELOG.md || { echo "no Unreleased section in CHANGELOG.md" >&2; exit 1; }
    sed -i '' 's/^version = ".*"$/version = "{{version}}"/' Cargo.toml
    cargo build --quiet
    git add Cargo.toml Cargo.lock
    git commit -m "release: v{{version}}"
    git tag -a "v{{version}}" -m "clapier v{{version}}"
    git push origin main "v{{version}}"
    echo "v{{version}} pushed; CI takes it from here"

# One command to the rabbit's control port (just ctl ping, just ctl color 7c5cff)
ctl *args:
    cargo run --release -q -p clapier --bin garenne-ctl -- {{args}}

# Watch the rabbits' log broadcasts, timestamped
listen:
    cargo run --release -q -p clapier --bin garenne-ctl -- listen

# The accounts' queries, checked again against the migrations, and their offline data (.sqlx/)
# written anew: after changing a query or adding a migration (needs sqlx-cli)
sqlx:
    #!/usr/bin/env bash
    set -euo pipefail
    db="$PWD/target/sqlx-dev.db"
    rm -f "$db"
    export DATABASE_URL="sqlite:$db"
    sqlx database create
    sqlx migrate run --source crates/clapier-accounts/migrations
    cargo sqlx prepare --workspace

# Builds as CI does, from .sqlx/ alone: a query whose offline data is missing fails here
sqlx-check:
    SQLX_OFFLINE=true cargo check -q -p clapier-accounts
