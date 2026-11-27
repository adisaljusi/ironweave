#!/usr/bin/env bash
set -euo pipefail
: "${IRONWEAVE_TEST_POSTGRES_URL:?Set the disposable project database URL}"
sql(){ docker compose -p ironweave exec -T postgres psql -X -v ON_ERROR_STOP=1 -U ironweave -d ironweave_test "$@"; }
schema=$(sql -Atc "SELECT 'iw_server_smoke_' || replace(gen_random_uuid()::text,'-','')")
[[ "$schema" =~ ^iw_server_smoke_[0-9a-f]{32}$ ]]
sql -c "CREATE SCHEMA $schema"
export IRONWEAVE_DATABASE_URL="${IRONWEAVE_TEST_POSTGRES_URL}?options=-csearch_path%3D${schema}"
umask 077
export IRONWEAVE_DATA_DIR=$(mktemp -d)
export IRONWEAVE_CREDENTIALS="$IRONWEAVE_DATA_DIR/credentials.json"
export IRONWEAVE_CURL_CONFIG="$IRONWEAVE_DATA_DIR/client.curl"
python3 - <<'PY'
import json, os, secrets
from pathlib import Path
token = secrets.token_urlsafe(32)
Path(os.environ["IRONWEAVE_CREDENTIALS"]).write_text(json.dumps({token:"demo"}))
Path(os.environ["IRONWEAVE_CURL_CONFIG"]).write_text(f'header = "Authorization: Bearer {token}"\n')
PY
export IRONWEAVE_BIND=$(python3 - <<'PY'
import socket
with socket.socket() as s:
    s.bind(("127.0.0.1",0))
    print("127.0.0.1:"+str(s.getsockname()[1]))
PY
)
export IRONWEAVE_URL="http://$IRONWEAVE_BIND"
target/debug/ironweave-server serve &
api=$!
target/debug/ironweave-server worker &
worker=$!
cleanup(){
  kill "$api" "$worker" 2>/dev/null || true
  wait "$api" "$worker" 2>/dev/null || true
  sql -c "DROP SCHEMA $schema CASCADE"
  python3 -c 'import os, shutil; shutil.rmtree(os.environ["IRONWEAVE_DATA_DIR"])'
}
trap cleanup EXIT
for _ in {1..80}; do
  if curl -fs "$IRONWEAVE_URL/ready"; then break; fi
  sleep .1
done
fixtures/server/smoke.sh
