#!/usr/bin/env bash
# Run the local site: the Rust API against the local game database, with the
# player-settings endpoint wired up so /settings can actually write, and the
# SvelteKit dev server in front of it.
#
# Two processes, one command:
#   * the API       http://127.0.0.1:8080   (Rust; release build, rebuilt when stale)
#   * the site      http://127.0.0.1:5173   (Vite, with hot reload; proxies /api)
#
# Open the site at 5173. There is nothing to see on 8080: it is the API, and it
# answers JSON.
#
# The settings token is the control server's own admin_token. It is read out of
# the control server's config at start time and never written anywhere: this
# repo is public, and the config it comes from is gitignored for the same
# reason.
#
#   ./scripts/dev.sh                 # site on :5173, API on :8080
#   ./scripts/dev.sh --stop          # stop both
#   ./scripts/dev.sh --restart       # stop, then start again
#   ./scripts/dev.sh --api-only      # just the API (no Node needed)
#   ./scripts/dev.sh --snapshot      # build a snapshot first, read stats from it
#                                    # and enable /db-export/<token>
#   PORT=9000 ./scripts/dev.sh       # API somewhere else
#   SITE_PORT=4000 ./scripts/dev.sh  # site somewhere else
#   BIND=0.0.0.0 ./scripts/dev.sh    # reachable from your network
#   SERVER_REPO=~/src/ga-server ./scripts/dev.sh
#
# Everything can also be set by hand instead:
#   WEB_CONTROL_API_URL=http://127.0.0.1:19020 WEB_CONTROL_API_TOKEN=... \
#     WEB_DB_LIVE=... ./target/release/webapi
set -euo pipefail

cd "$(dirname "$0")/.."
ROOT="$PWD"
SERVER_REPO="${SERVER_REPO:-$ROOT/../commonwealth-ga-server}"
CONTROL_CONFIG="${CONTROL_CONFIG:-$SERVER_REPO/control-server.json}"
PORT="${PORT:-8080}"
# So `--stop` can find the server without anyone reaching for pgrep. The pid
# survives `exec`: the shell is replaced, not forked.
PIDFILE="${PIDFILE:-/tmp/commonwealth-webapi.$PORT.pid}"
# Loopback by default; set BIND=0.0.0.0 to reach the site from another machine
# (a phone on the same network, say).
BIND="${BIND:-127.0.0.1}"

# Stop a running server: SIGTERM, then give it the same grace the server itself
# allows before insisting.
stop_server() {
  if [[ ! -f "$PIDFILE" ]]; then
    echo "no server recorded for port $PORT ($PIDFILE)" >&2
    return 1
  fi
  local pid
  pid=$(cat "$PIDFILE" 2>/dev/null || true)
  if [[ -z "$pid" ]] || ! kill -0 "$pid" 2>/dev/null; then
    echo "nothing running on port $PORT (stale pidfile removed)" >&2
    rm -f "$PIDFILE"
    return 1
  fi
  echo "stopping pid $pid…" >&2
  kill "$pid" 2>/dev/null || true
  for _ in $(seq 1 60); do
    if ! kill -0 "$pid" 2>/dev/null; then
      echo "stopped" >&2
      rm -f "$PIDFILE"
      return 0
    fi
    sleep 0.1
  done
  echo "still alive after 6s — killing" >&2
  kill -9 "$pid" 2>/dev/null || true
  rm -f "$PIDFILE"
  return 0
}

case "${1:-}" in
  --stop|-s) stop_server; exit $? ;;
  --restart|-r) stop_server || true; shift ;;
  --help|-h)
    sed -n '2,20p' "$0" | sed 's/^# \{0,1\}//'
    exit 0
    ;;
esac

# Rebuild when the binary is missing OR older than the sources. A stale binary
# serves the old behaviour and makes a fresh change look broken: that is exactly
# how a missing database column sat undetected behind a build from minutes ago.
if [[ ! -f "$ROOT/target/release/webapi" ]] ||
   [[ -n "$(find "$ROOT/crates" "$ROOT/Cargo.toml" -newer "$ROOT/target/release/webapi" -print -quit 2>/dev/null)" ]]; then
  echo "building webapi…" >&2
  (cd "$ROOT" && cargo build --release)
fi

# Snapshot mode: publish a redacted copy now, point the site at it, and hand out
# a local export token so /db-export is testable. Mirrors what the snapshotter
# service does on a timer in production.
snapshot_mode=0
api_only=0
for arg in "$@"; do
  case "$arg" in
    --snapshot) snapshot_mode=1 ;;
    --api-only) api_only=1 ;;
  esac
done
SITE_PORT="${SITE_PORT:-5173}"

# Fail early and clearly if the port is taken — the raw bind error arrives after
# the snapshot work, which makes it look like the snapshotter failed.
port_taken() {
  command -v ss >/dev/null && ss -ltn 2>/dev/null | grep -q "[:.]$1\b"
}
if port_taken "$PORT"; then
  echo "port $PORT is already in use (the API)." >&2
  echo "Stop it:  ./scripts/dev.sh --stop" >&2
  echo "Or move:  PORT=8081 ./scripts/dev.sh$([[ $snapshot_mode -eq 1 ]] && echo ' --snapshot')" >&2
  exit 1
fi
if [[ $api_only -eq 0 ]] && port_taken "$SITE_PORT"; then
  echo "port $SITE_PORT is already in use (the site)." >&2
  echo "Stop it:  ./scripts/dev.sh --stop" >&2
  echo "Or move:  SITE_PORT=4000 ./scripts/dev.sh" >&2
  exit 1
fi

if [[ $snapshot_mode -eq 1 ]]; then
  if [[ ! -x "$ROOT/target/release/snapshotter" ]]; then
    echo "building snapshotter…" >&2
    (cd "$ROOT" && cargo build --release -p snapshotter)
  fi
  export WEB_DB_SNAPSHOT="${WEB_DB_SNAPSHOT:-$ROOT/site-data/snapshot.db}"
  echo "snapshotting $SERVER_REPO/server.db -> $WEB_DB_SNAPSHOT"
  WEB_DB_LIVE="${WEB_DB_LIVE:-$SERVER_REPO/server.db}" \
  WEB_DB_SNAPSHOT="$WEB_DB_SNAPSHOT" \
    "$ROOT/target/release/snapshotter" --once
  # A local token, so the download route exists while testing. Never used in
  # production: there the value comes from a deploy secret.
  export WEB_DB_EXPORT_TOKEN="${WEB_DB_EXPORT_TOKEN:-dev-export-token}"
fi

token=""
if [[ -f "$CONTROL_CONFIG" ]]; then
  token=$(python3 - "$CONTROL_CONFIG" <<'PY'
import json, re, sys
try:
    # The control server allows // comments and trailing commas.
    text = re.sub(r'("(?:\\.|[^"\\])*")|//[^\n]*', lambda m: m[1] or "", open(sys.argv[1]).read())
    text = re.sub(r'("(?:\\.|[^"\\])*")|,(?=\s*[}\]])', lambda m: m[1] or "", text)
    print(json.loads(text).get("admin_token", ""))
except Exception:
    print("")
PY
)
fi

if [[ -z "$token" ]]; then
  cat >&2 <<'MSG'
No control-server token found, so /settings will render read-only.

To enable it: point CONTROL_CONFIG at the control server's config, or export
WEB_CONTROL_API_TOKEN with the value of its admin_token. The control server
also needs settings_api_port set (19020 here).
MSG
fi

# Same database the local control server writes to, so a change made in the UI
# is read straight back: there is no snapshot in the middle.
export WEB_DB_LIVE="${WEB_DB_LIVE:-$SERVER_REPO/server.db}"
export WEB_DB_SITE="${WEB_DB_SITE:-$ROOT/site-data/site.db}"
export WEB_BIND="$BIND:$PORT"
export WEB_CONTROL_API_URL="${WEB_CONTROL_API_URL:-http://127.0.0.1:19020}"
[[ -n "$token" ]] && export WEB_CONTROL_API_TOKEN="${WEB_CONTROL_API_TOKEN:-$token}"

# The map maker: on when the server repo has a map worker configured. The worker
# runs for as long as this script does.
MAP_TOOLS="$SERVER_REPO/tools/udk-maps"
MAP_CONFIG="${MAP_CONFIG:-$MAP_TOOLS/mapworker.json}"
map_worker=0
if [[ -f "$MAP_CONFIG" ]]; then
  map_worker=1
  map_path() { python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))[sys.argv[2]])' "$MAP_CONFIG" "$1"; }
  export WEB_MAP_INBOX="${WEB_MAP_INBOX:-$(map_path inbox)}" WEB_MAP_OUTBOX="${WEB_MAP_OUTBOX:-$(map_path outbox)}"
  export WEB_MAPS_DIR="${WEB_MAPS_DIR:-$ROOT/site-data/maps}"
fi

echo "live db : $WEB_DB_LIVE"
echo "maps    : $([[ $map_worker -eq 1 ]] && echo "worker with $MAP_CONFIG" || echo "off (no $MAP_CONFIG)")"
echo "site db : $WEB_DB_SITE"
echo "settings: $WEB_CONTROL_API_URL $([[ -n "${WEB_CONTROL_API_TOKEN:-}" ]] && echo '(token set)' || echo '(no token — read-only)')"
echo "api     : http://$BIND:$PORT   (JSON only — this is not the website)"
if [[ $api_only -eq 0 ]]; then
  echo "site    : http://$BIND:$SITE_PORT   <-- open this"
fi
if [[ -n "${WEB_DB_SNAPSHOT:-}" ]]; then
  echo "stats   : from $WEB_DB_SNAPSHOT"
fi
if [[ -n "${WEB_DB_EXPORT_TOKEN:-}" ]]; then
  echo "export  : http://$BIND:$PORT/db-export/$WEB_DB_EXPORT_TOKEN"
fi
echo "stop    : Ctrl-C, or ./scripts/dev.sh --stop"

# Written after every check has passed: a pidfile for a server that never bound
# would send `--stop` after the wrong process.
echo $$ > "$PIDFILE"

if [[ $api_only -eq 1 ]]; then
  exec "$ROOT/target/release/webapi"
fi

# The dev server needs its dependencies once. `npm ci` rather than `install` so
# the lockfile wins, exactly as CI and the image do it.
#
# Vite needs Node 20.19 or newer. With an older one on this machine the site runs
# in the same Node image that production uses.
NODE_IMAGE="node:22-alpine"
SITE_CONTAINER="commonwealth-site-dev.$SITE_PORT"
node_ok=0
if command -v node >/dev/null &&
   node -e 'const [a, b] = process.versions.node.split(".").map(Number); process.exit(a > 20 || (a === 20 && b >= 19) ? 0 : 1)'; then
  node_ok=1
else
  echo "node    : $(node --version 2>/dev/null || echo none) is too old, using $NODE_IMAGE" >&2
fi
in_node() {
  docker run --rm --init --network host --user "$(id -u):$(id -g)" -e HOME=/tmp -e VITE_API_TARGET \
    -v "$ROOT/web:/app" -w /app "$@"
}
if [[ ! -d "$ROOT/web/node_modules" && $node_ok -eq 0 ]]; then
  in_node "$NODE_IMAGE" npm ci --no-audit --no-fund
elif [[ ! -d "$ROOT/web/node_modules" ]]; then
  echo "installing frontend dependencies…" >&2
  (cd "$ROOT/web" && npm ci --no-audit --no-fund)
fi

api_pid=""
site_pid=""
worker_pid=""
# Stop what we started, and nothing else. Vite is run directly rather than
# through `npm run dev`: npm forks a shell that forks the server, and the pid we
# hold would then be the one process that can die without the site dying.
stop_children() {
  trap - INT TERM
  for pid in "$site_pid" "$api_pid" "$worker_pid"; do
    [[ -n "$pid" ]] && kill "$pid" 2>/dev/null || true
  done
  for _ in $(seq 1 50); do
    alive=0
    for pid in "$site_pid" "$api_pid" "$worker_pid"; do
      [[ -n "$pid" ]] && kill -0 "$pid" 2>/dev/null && alive=1
    done
    [[ $alive -eq 0 ]] && break
    sleep 0.1
  done
  for pid in "$site_pid" "$api_pid" "$worker_pid"; do
    [[ -n "$pid" ]] && kill -9 "$pid" 2>/dev/null || true
  done
  rm -f "$PIDFILE"
}
trap 'stop_children' INT TERM

if [[ $map_worker -eq 1 ]]; then
  python3 "$MAP_TOOLS/map_worker.py" run "$MAP_CONFIG" &
  worker_pid=$!
fi

"$ROOT/target/release/webapi" &
api_pid=$!

# Give the API a moment to bind, so the first page load finds it: Vite proxies
# /api, and a proxy to nothing is a confusing way to start a session.
for _ in $(seq 1 40); do
  curl -s -o /dev/null -m 1 "http://127.0.0.1:$PORT/api/health" 2>/dev/null && break
  sleep 0.25
done

# The site. Hot reload for Svelte changes; /api goes to the process above.
(
  cd "$ROOT/web"
  export VITE_API_TARGET="http://127.0.0.1:$PORT"
  if [[ $node_ok -eq 0 ]]; then
    exec docker run --rm --init --name "$SITE_CONTAINER" --network host --user "$(id -u):$(id -g)" \
      -e HOME=/tmp -e VITE_API_TARGET -v "$ROOT/web:/app" -w /app "$NODE_IMAGE" \
      node node_modules/vite/bin/vite.js dev --host "$BIND" --port "$SITE_PORT"
  fi
  exec node node_modules/vite/bin/vite.js dev --host "$BIND" --port "$SITE_PORT"
) &
site_pid=$!

# Whichever exits first ends the session: a half-running dev loop is worse than
# none, because the half that is missing is not the one you are looking at.
wait -n "$api_pid" "$site_pid" || true
stop_children
echo "stopped" >&2
