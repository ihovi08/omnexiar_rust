#!/bin/sh
# Runs ON the VPS, from /opt/omnexiar-rust (the Deploy workflow copies it there and loads the image first).
#   sh remote.sh check          # read-only: Next.js stack found, 2FA accounts, image loaded. Changes nothing.
#   sh remote.sh deploy         # first time: switch omnexiar.com from Next.js to Rust; after that: update the Rust app
#   sh remote.sh back-to-next   # put omnexiar.com back on the Next.js app (its data is as it was at the switch)
#
# First deploy (the switch):
#   1. backup of production (the Next.js stack's own backup script)
#   2. the Next.js app stops (Caddy shows an error page for a few minutes), so no writes are lost
#   3. production database and uploaded files are copied into the Rust stack
#   4. the Rust app starts and must be healthy, then the Rust stack's Caddy takes over ports 80/443
#   5. https://<domain>/api/health must answer through Caddy; any failure puts the Next.js app back
# The Next.js stack's database, files and images are never changed or deleted.
set -eu
cd "$(dirname "$0")"
MODE="${1:-check}"
NEXT=/opt/omnexiar
DC="docker compose -p omnexiar-rust --env-file .env.rust -f compose.yml"
next_dc() { (cd "$NEXT" && docker compose --env-file .env.docker "$@"); }
NEXT_PG=omnexiar-postgres-1
RUST_PG=omnexiar-rust-postgres-1
say() { echo "• $*"; }
fail() { echo "✗ $*"; exit 1; }

wait_healthy() { # container
  for i in $(seq 1 60); do
    s=$(docker inspect -f '{{.State.Health.Status}}' "$1" 2>/dev/null || echo none)
    [ "$s" = healthy ] && return 0; sleep 3
  done; return 1
}
switched() { [ -f .switched ]; }

# ---------- checks (also run before every deploy) ----------
# After the switch the Next.js stack may be gone (it was removed on 2026-12-20): settings come from .env.rust.
if switched; then SETTINGS=.env.rust; else SETTINGS="$NEXT/.env.docker"; fi
[ -f "$SETTINGS" ] || fail "Settings file $SETTINGS is missing."
docker image inspect omnexiar-rust:latest >/dev/null 2>&1 || fail "Image omnexiar-rust:latest isn't loaded."
DOMAIN=$(grep -E '^OMX_DOMAIN=' "$SETTINGS" | tail -1 | cut -d= -f2- | tr -d '"'"'")
[ -n "$DOMAIN" ] || fail "OMX_DOMAIN isn't set in $SETTINGS."
say "Domain: $DOMAIN"
if ! switched; then
  docker inspect "$NEXT_PG" >/dev/null 2>&1 || fail "Production Postgres ($NEXT_PG) isn't running."
  # Two-factor accounts sign in with the secrets the Next.js app saved, so the Rust app needs the same key(s):
  # MFA_ENCRYPTION_KEY and/or AUTH_SECRET from the Next.js settings (copied into .env.rust, never printed).
  MFA_KEYS=$(grep -cE '^(MFA_ENCRYPTION_KEY|AUTH_SECRET)=.' "$NEXT/.env.docker" || true)
  TFA=$(docker exec "$NEXT_PG" psql -U omnexiar -d omnexiar -Atc "select role || ': ' || count(*) from \"User\" where \"totpEnabledAt\" is not null and active group by role order by role" | tr '\n' ' ')
  TFA_OWNERS=$(docker exec "$NEXT_PG" psql -U omnexiar -d omnexiar -Atc "select count(*) from \"User\" where \"totpEnabledAt\" is not null and active and role = 'ADMIN'")
  NO_TFA_OWNERS=$(docker exec "$NEXT_PG" psql -U omnexiar -d omnexiar -Atc "select count(*) from \"User\" where \"totpEnabledAt\" is null and active and role = 'ADMIN'")
  say "Accounts with two-factor sign-in: ${TFA:-none}"
  say "Two-factor keys found in the Next.js settings: $MFA_KEYS"
  if [ "$MFA_KEYS" = 0 ]; then
    say "Without a key, two-factor accounts can't sign in to the Rust app. Owners without two-factor: $NO_TFA_OWNERS"
    [ "$NO_TFA_OWNERS" = 0 ] && BLOCK="No owner could sign in after the switch (two-factor key missing)."
  fi
else
  say "Already on the Rust app (switched $(cat .switched))."
fi
df -h / | tail -1 | awk '{print "• Disk: " $3 " used of " $2 " (" $5 ")"}'
[ "$MODE" = check ] && { [ -n "${BLOCK:-}" ] && echo "✗ $BLOCK" || say "Check passed. Nothing was changed."; exit 0; }

# ---------- back to Next.js ----------
if [ "$MODE" = back-to-next ]; then
  switched || fail "omnexiar.com isn't on the Rust app."
  [ -f "$NEXT/.env.docker" ] || fail "The Next.js stack was removed from $NEXT; there is nothing to go back to (its last backup is in /opt/omnexiar-backups/final-next-20261220)."
  $DC stop caddy app
  next_dc up -d app caddy
  wait_healthy omnexiar-app-1 || fail "The Next.js app didn't become healthy — check: cd $NEXT && docker compose --env-file .env.docker logs app"
  rm -f .switched
  say "omnexiar.com is on the Next.js app again. The Rust stack's data is kept (docker volumes omnexiar-rust_*)."
  exit 0
fi
[ "$MODE" = deploy ] || fail "Unknown mode: $MODE"
[ -n "${BLOCK:-}" ] && fail "$BLOCK Nothing was changed."

# ---------- settings for the Rust stack (made once, kept on the server) ----------
if [ ! -f .env.rust ]; then
  umask 077
  rand() { head -c "$1" /dev/urandom | base64 | tr -d '\n/+=' | cut -c1-"$1"; }
  {
    echo "OMX_DOMAIN=$DOMAIN"
    grep -E '^OMX_WWW=' "$NEXT/.env.docker" || true
    echo "POSTGRES_PASSWORD=$(rand 40)"
    echo "SESSION_SECRET=$(rand 48)"
    # Same document seal as the Next.js app, so contracts it sealed keep verifying and new ones match.
    grep -E '^(SEAL_P12_BASE64|SEAL_P12_PASSPHRASE|SEAL_CONTACT|MAIL_FROM|MFA_ENCRYPTION_KEY|AUTH_SECRET)=' "$NEXT/.env.docker" || true
  } > .env.rust
  chmod 600 .env.rust
  say "Created .env.rust (new database password and session secret; seal and two-factor settings copied from the Next.js stack)."
fi
grep -q '^SEAL_P12_BASE64=' .env.rust || say "Note: the Next.js stack has no SEAL_P12_BASE64; the Rust app makes its own seal certificate (kept in volume omnexiar-rust_appdata)."

# ---------- update (already switched) ----------
if switched; then
  docker image inspect omnexiar-rust:current >/dev/null 2>&1 && docker tag omnexiar-rust:current omnexiar-rust:previous || true
  $DC up -d app
  if wait_healthy omnexiar-rust-app-1; then
    docker tag omnexiar-rust:latest omnexiar-rust:current
    docker exec omnexiar-rust-caddy-1 caddy reload --config /etc/caddy/Caddyfile >/dev/null 2>&1 || $DC up -d caddy
    say "Updated."
  else
    echo "✗ New version isn't healthy — putting the previous one back."
    docker image inspect omnexiar-rust:previous >/dev/null 2>&1 || fail "No previous image to go back to."
    docker tag omnexiar-rust:previous omnexiar-rust:latest
    $DC up -d app && wait_healthy omnexiar-rust-app-1 && fail "Rolled back to the previous version." || fail "Rollback failed too — check: $DC logs app"
  fi
  docker image prune -f >/dev/null 2>&1 || true
  exit 0
fi

# ---------- the switch ----------
say "1/5 Backup of production"
(cd "$NEXT" && ./docker/backup.sh | tail -1)

restore_next() { echo "✗ $1 — putting the Next.js app back."; $DC stop caddy app >/dev/null 2>&1 || true; next_dc up -d app caddy; exit 1; }

say "2/5 Stopping the Next.js app (the site shows an error page until the switch is done)"
$DC up -d postgres
wait_healthy "$RUST_PG" || restore_next "The Rust stack's Postgres didn't start"
next_dc stop app

say "3/5 Copying the production database and uploaded files"
EXISTING=$(docker exec "$RUST_PG" psql -U omnexiar -d omnexiar -Atc "select count(*) from information_schema.tables where table_schema = 'public'")
[ "$EXISTING" = 0 ] || restore_next "The Rust stack's database already has tables (an earlier attempt?). Remove volume omnexiar-rust_pgdata first"
docker exec "$NEXT_PG" pg_dump -U omnexiar -d omnexiar --no-owner --no-acl \
  | docker exec -i "$RUST_PG" psql -q -v ON_ERROR_STOP=1 -U omnexiar -d omnexiar >/dev/null || restore_next "Copying the database failed"
USERS_NEXT=$(docker exec "$NEXT_PG" psql -U omnexiar -d omnexiar -Atc 'select count(*) from "User"')
USERS_RUST=$(docker exec "$RUST_PG" psql -U omnexiar -d omnexiar -Atc 'select count(*) from "User"')
[ "$USERS_NEXT" = "$USERS_RUST" ] || restore_next "The copy doesn't match ($USERS_RUST of $USERS_NEXT users)"
say "Database copied ($USERS_RUST users)."
$DC create app >/dev/null 2>&1 # makes the upload volume (omnexiar-rust_uploads) without starting the app
docker run --rm -v omnexiar_omnexiar-uploads:/from:ro -v omnexiar-rust_uploads:/to alpine:3.22 \
  sh -c 'cp -a /from/. /to/ && chown -R 1000:1000 /to' || restore_next "Copying uploaded files failed"
say "Uploaded files copied."

say "4/5 Starting the Rust app"
docker tag omnexiar-rust:latest omnexiar-rust:current
$DC up -d app
wait_healthy omnexiar-rust-app-1 || restore_next "The Rust app didn't become healthy ($DC logs app)"

say "5/5 Moving omnexiar.com to the Rust app"
next_dc stop caddy
$DC up -d caddy
ok=0
for i in $(seq 1 30); do
  if curl -fsS --max-time 5 --resolve "$DOMAIN:443:127.0.0.1" "https://$DOMAIN/api/health" >/dev/null 2>&1; then ok=1; break; fi
  sleep 2
done
[ "$ok" = 1 ] || restore_next "https://$DOMAIN/api/health didn't answer through Caddy"
date -u +%Y-%m-%dT%H:%MZ > .switched
say "Done: https://$DOMAIN is the Rust app. The Next.js app is stopped, its data untouched (sh remote.sh back-to-next to go back)."
