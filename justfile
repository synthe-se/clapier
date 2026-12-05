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

# docs/hosting.md: cross-built here (x86-64 Linux, static against musl, cargo-zigbuild), sent with
# garenne, the lapin image (built in nabgcc), the backup script and the user unit to the host's
# apps user over ssh, restarted, then checked through Caddy. The binary that was running stays as
# bin/clapier.previous; secrets/mail.env is never sent nor touched. Arguments are positional:
# just publish-hosted yuki-apps ../nabgcc/lapin/target/lapin-full.sim
# The tribe's files (what every rabbit of the clapier can play: the choreographies and sounds
# under <tribe>/vl, garenne/overlay/common by default, kept out of git) go with it when that
# folder is there: added to the host's overlay/common/vl, nothing removed there.

# The hosted clapier (clapier.synthe.se) published to its server and restarted
publish-hosted host="yuki-apps" lapin="../nabgcc/lapin/target/lapin-full.sim" origin="https://clapier.synthe.se" tribe="garenne/overlay/common": web garenne
    #!/usr/bin/env bash
    set -euo pipefail
    test -f "{{lapin}}" || { echo "no lapin image at {{lapin}}: in nabgcc, cd lapin && ./build.sh, then tools/mkfirmware lapin/target/lapin-full.bin lapin/target/lapin-full.sim (or name another as the second argument)" >&2; exit 1; }
    echo "== build: clapier for x86_64-unknown-linux-musl"
    SQLX_OFFLINE=true cargo zigbuild --release --locked --target x86_64-unknown-linux-musl -p clapier
    echo "== its place on {{host}}"
    ssh {{host}} 'mkdir -p ~/clapier/bin ~/clapier/overlay ~/.config/systemd/user && install -d -m 700 ~/clapier/secrets'
    echo "== the files"
    rsync -a --chmod=F755 target/x86_64-unknown-linux-musl/release/clapier {{host}}:clapier/bin/clapier.next
    rsync -a --chmod=F755 deploy/clapier-backup {{host}}:clapier/bin/clapier-backup
    rsync -a --chmod=F755 deploy/clapier-lame {{host}}:clapier/bin/clapier-lame
    rsync -a --chmod=F644 garenne/build/garenne.bin {{host}}:clapier/garenne.bin
    rsync -a --chmod=F644 "{{lapin}}" {{host}}:clapier/lapin.sim
    rsync -a --chmod=F644 deploy/clapier-mail.env.example {{host}}:clapier/mail.env.example
    rsync -a --chmod=F644 deploy/clapier-hosted.service {{host}}:.config/systemd/user/clapier.service
    if [ -d "{{tribe}}/vl" ]; then
      echo "== the tribe's files (choreographies, sounds): added to the host's, nothing removed there"
      rsync -a --chmod=D700,F600 --exclude '.*' --exclude 'bc.jsp' --exclude '/say' --exclude '/fw' --exclude '/msg' "{{tribe}}/vl/" {{host}}:clapier/overlay/common/vl/
    fi
    echo "== start"
    ssh {{host}} 'cd ~/clapier/bin && { [ ! -e clapier ] || cp -p clapier clapier.previous; } && mv clapier.next clapier && systemctl --user daemon-reload && systemctl --user enable clapier.service && systemctl --user restart clapier.service && sleep 2 && systemctl --user is-active clapier.service'
    echo "== through Caddy: the web app's health, and the rabbits' door (plain HTTP, no redirect)"
    curl -fsS --max-time 10 "{{origin}}/health"; echo
    host_name=$(printf '%s' "{{origin}}" | sed -e 's|^https://||' -e 's|/.*||')
    code=$(curl -sS -o /dev/null --max-time 10 -w '%{http_code}' "http://$host_name/vl/bc.jsp")
    case "$code" in 30?) echo "the rabbits' door redirects ($code): the Caddy site is not the one in mailing-infra" >&2; exit 1 ;; esac
    echo "http://$host_name/vl/bc.jsp answers $code, no redirect"
    echo "== what it said at start (adoption on, lapin kept, the line over TLS, the voice)"
    ssh {{host}} 'journalctl --user -u clapier.service --since "-2min" -o cat | grep -E "adoption (on|off)|lapin: |line over TLS|voice" | tail -6' || echo "(the user journal is not readable as this user: sudo journalctl _SYSTEMD_USER_UNIT=clapier.service)"

# Anything after the host goes to journalctl in place of "-f -n 200": just logs yuki-apps --since -1h,
# just logs yuki-apps -g 'WARN|ERROR' --since today, just logs yuki-apps -n 1000 --no-pager

# The hosted clapier's log, followed live: its last 200 lines, then what comes (Ctrl-C to leave)
logs host="yuki-apps" *args="-f -n 200":
    ssh -t {{host}} journalctl --user -u clapier.service -o cat {{args}}

# docs/hosting.md, "The voice": Piper 1.9.0 (GPL-3.0-or-later, a separate program) in a venv under
# ~/clapier/voice, the voices fr_FR-siwis-medium and en_GB-cori-medium (CC BY 4.0) beside it,
# clapier-piper (each sentence a transient service of the user's systemd, in its own sandbox),
# LAME from the host's packages (mailing-infra: base_packages_extra), ~/clapier/voice.env
# pointing clapier at them; one sentence said through clapier-piper as a check, then a
# restart. Run again, it changes nothing. Without it the voice features are simply absent

# The hosted clapier's optional voice installed on its server
publish-voice host="yuki-apps":
    #!/usr/bin/env bash
    set -euo pipefail
    ssh {{host}} 'mkdir -p ~/clapier/voice'
    rsync -a --chmod=F755 deploy/clapier-piper {{host}}:clapier/voice/clapier-piper.next
    ssh {{host}} 'bash -s' <<'VOICE'
    set -euo pipefail
    command -v lame >/dev/null || { echo "no lame on the host: mailing-infra's base_packages_extra (just apply yuki --tags base)" >&2; exit 1; }
    v=$HOME/clapier/voice
    mv "$v/clapier-piper.next" "$v/clapier-piper"
    mkdir -p "$v/voices"
    [ -x "$v/piper/bin/python3" ] || python3 -m venv "$v/piper"
    "$v/piper/bin/pip" install --quiet --disable-pip-version-check piper-tts==1.9.0
    [ -x "$v/piper/bin/piper-tts" ] || [ -x "$v/piper/bin/piper" ] || { echo "piper-tts installed no command in $v/piper/bin" >&2; exit 1; }
    ctl=/sys/fs/cgroup/user.slice/user-$(id -u).slice/user@$(id -u).service/cgroup.controllers
    for c in cpu memory; do grep -qw "$c" "$ctl" || echo "warning: the $c controller is not delegated to this user's systemd ($ctl): the voice's $c limit is not enforced" >&2; done
    base=https://huggingface.co/rhasspy/piper-voices/resolve/main
    for m in fr/fr_FR/siwis/medium/fr_FR-siwis-medium en/en_GB/cori/medium/en_GB-cori-medium; do
      f=${m##*/}
      [ -s "$v/voices/$f.onnx" ] || curl -fsSL -o "$v/voices/$f.onnx" "$base/$m.onnx"
      [ -s "$v/voices/$f.onnx.json" ] || curl -fsSL -o "$v/voices/$f.onnx.json" "$base/$m.onnx.json"
    done
    mkdir -p "$HOME/clapier/overlay/.voice-check" && t=$(mktemp -d "$HOME/clapier/overlay/.voice-check/XXXXXX")
    echo "Il est dix-neuf heures." | nice -n 19 "$v/clapier-piper" -m "$v/voices/fr_FR-siwis-medium.onnx" -f "$t/check.wav" >/dev/null
    lame --quiet -t -m m --resample 32 --cbr -b 48 "$t/check.wav" "$t/check.mp3"
    echo "the voice speaks: $(stat -c %s "$t/check.wav") bytes of WAV, $(stat -c %s "$t/check.mp3") of MP3"
    rm -rf "$HOME/clapier/overlay/.voice-check"
    printf 'CLAPIER_PIPER=%s\nCLAPIER_VOICES=%s\n' "$v/clapier-piper" "$v/voices" > "$HOME/clapier/voice.env"
    systemctl --user restart clapier.service && sleep 2 && systemctl --user is-active clapier.service
    VOICE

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
