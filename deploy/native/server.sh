#!/bin/sh
# Runs ON the VPS as root, from /opt/omnexiar/deploy (the Deploy workflow copies deploy/native/ there).
# Omnexiar without Docker: the app is a systemd service (omnexiar.service, user omx), with Postgres from Ubuntu and
# Caddy as its own systemd service in front of it.
#
#   sh server.sh check              read-only status. Changes nothing.
#   sh server.sh deploy <release>   install/update the app from /opt/omnexiar/incoming/<release>.tgz.
#        First time (old Docker stack still serving): installs Postgres and Caddy, copies the database, uploaded
#        files, app data and HTTPS certificates out of the old Docker stack, starts the app, moves ports 80/443 to it,
#        then backs up and removes Docker completely. Any failure before the switch puts the old stack back.
#        After that: switches to the new release and rolls back to the previous one if it isn't healthy.
set -eu
cd "$(dirname "$0")"
MODE="${1:-check}"
ROOT=/opt/omnexiar
DATA=/var/lib/omnexiar
ENVF=/etc/omnexiar/omnexiar.env
OLD_DIR=/opt/omnexiar-rust
CADDY_VERSION=2.11.9
say() { echo "• $*"; }
fail() { echo "✗ $*"; exit 1; }
native() { [ -f /etc/omnexiar/.native ]; }
healthy() { # url
  for i in $(seq 1 40); do curl -fsS --max-time 3 "$1" >/dev/null 2>&1 && return 0; sleep 2; done; return 1
}
setting() { grep -E "^$1=" "$2" | tail -1 | cut -d= -f2- | tr -d '"'"'"; }

# ---------- check ----------
if [ "$MODE" = check ]; then
  if native; then
    say "Running without Docker (since $(cat /etc/omnexiar/.native))."
    say "App: $(systemctl is-active omnexiar) — release $(basename "$(readlink -f $ROOT/current)")"
    say "Caddy: $(systemctl is-active caddy) · Postgres: $(systemctl is-active postgresql)"
    curl -fsS --max-time 5 http://127.0.0.1:4100/api/health >/dev/null && say "Health check: ok" || say "Health check: FAILED"
    command -v docker >/dev/null && say "Docker: still installed." || say "Docker: not installed."
  else
    [ -f "$OLD_DIR/.env.rust" ] || fail "Neither the app nor the old Docker stack ($OLD_DIR) was found."
    say "Still on the old Docker stack. 'deploy' moves the app off Docker and removes Docker."
    say "Domain: $(setting OMX_DOMAIN $OLD_DIR/.env.rust)"
  fi
  df -h / | tail -1 | awk '{print "• Disk: " $3 " used of " $2 " (" $5 ")"}'
  say "Check passed. Nothing was changed."
  exit 0
fi

[ "$MODE" = deploy ] || fail "Unknown mode: $MODE"
REL="${2:-}"
[ -n "$REL" ] && [ -f "$ROOT/incoming/$REL.tgz" ] || fail "Release $ROOT/incoming/$REL.tgz not found."

# Unpacks a release into $ROOT/releases/<release> (binary + web app).
unpack() {
  rm -rf "$ROOT/releases/$REL.tmp"; mkdir -p "$ROOT/releases/$REL.tmp"
  tar -C "$ROOT/releases/$REL.tmp" -xzf "$ROOT/incoming/$REL.tgz"
  [ -x "$ROOT/releases/$REL.tmp/omnexiar-server" ] && [ -f "$ROOT/releases/$REL.tmp/web/dist/index.html" ] || fail "Release $REL is incomplete."
  rm -rf "$ROOT/releases/$REL"; mv "$ROOT/releases/$REL.tmp" "$ROOT/releases/$REL"
  chown -R root:root "$ROOT/releases/$REL"; chmod -R a+rX "$ROOT/releases/$REL"
}
point_to() { ln -sfn "$ROOT/releases/$1" "$ROOT/current.new" && mv -T "$ROOT/current.new" "$ROOT/current"; }
install_units() {
  install -m 644 omnexiar.service /etc/systemd/system/omnexiar.service
  install -m 644 caddy.service /etc/systemd/system/caddy.service
  install -d -m 755 /etc/caddy && install -m 644 Caddyfile /etc/caddy/Caddyfile
  install -m 700 backup.sh "$ROOT/backup.sh"
  echo "15 3 * * * root $ROOT/backup.sh >> /var/log/omnexiar-backup.log 2>&1" > /etc/cron.d/omnexiar-backup
  systemctl daemon-reload
}

# ---------- update (already native) ----------
if native; then
  unpack
  PREV=$(basename "$(readlink -f "$ROOT/current")")
  install_units
  point_to "$REL"
  systemctl restart omnexiar
  if healthy http://127.0.0.1:4100/api/health; then
    systemctl reload caddy || systemctl restart caddy
    ls -1t "$ROOT/releases" | tail -n +4 | sed "s#^#$ROOT/releases/#" | xargs -r rm -rf
    rm -f "$ROOT/incoming/$REL.tgz"
    say "Updated to $REL."
    exit 0
  fi
  echo "✗ $REL isn't healthy — putting $PREV back."
  point_to "$PREV"; systemctl restart omnexiar
  healthy http://127.0.0.1:4100/api/health && fail "Rolled back to $PREV." || fail "Rollback failed too — check: journalctl -u omnexiar"
fi

# ---------- first time: move off Docker, then remove it ----------
OLD="$OLD_DIR/.env.rust"
[ -f "$OLD" ] || fail "Old stack settings ($OLD) not found."
DOMAIN=$(setting OMX_DOMAIN "$OLD"); [ -n "$DOMAIN" ] || fail "OMX_DOMAIN missing in $OLD."
WWW=$(setting OMX_WWW "$OLD")
PGPASS=$(setting POSTGRES_PASSWORD "$OLD"); [ -n "$PGPASS" ] || fail "POSTGRES_PASSWORD missing in $OLD."
APP_C=omnexiar-rust-app-1; PG_C=omnexiar-rust-postgres-1; CADDY_C=omnexiar-rust-caddy-1
docker inspect "$PG_C" >/dev/null 2>&1 || fail "Old Postgres ($PG_C) isn't there."

say "1/8 Backup"
B0=/opt/omnexiar-backups/before-native-$(date -u +%Y%m%d-%H%M%S)
(umask 077; mkdir -p "$B0")
docker exec "$PG_C" pg_dump -U omnexiar -d omnexiar --format=custom --compress=9 > "$B0/db.dump" || fail "Backup failed; nothing was changed."
docker exec "$APP_C" tar -C /data -czf - uploads > "$B0/uploads.tgz" || fail "Backup failed; nothing was changed."
docker exec "$APP_C" tar -C /app -czf - .data > "$B0/appdata.tgz" || fail "Backup failed; nothing was changed."
say "Backup in $B0 ($(du -sh "$B0" | cut -f1))."

say "2/8 Installing Postgres and Caddy $CADDY_VERSION"
export DEBIAN_FRONTEND=noninteractive
apt-get update -q >/dev/null
apt-get install -y -q postgresql curl ca-certificates >/dev/null
systemctl enable --now postgresql >/dev/null
T=$(mktemp -d)
curl -fsSL -o "$T/caddy.tgz" "https://github.com/caddyserver/caddy/releases/download/v$CADDY_VERSION/caddy_${CADDY_VERSION}_linux_amd64.tar.gz"
curl -fsSL -o "$T/sums.txt" "https://github.com/caddyserver/caddy/releases/download/v$CADDY_VERSION/caddy_${CADDY_VERSION}_checksums.txt"
(cd "$T" && grep " caddy_${CADDY_VERSION}_linux_amd64.tar.gz\$" sums.txt | sed "s# caddy_${CADDY_VERSION}_linux_amd64.tar.gz\$# caddy.tgz#" | sha512sum -c - >/dev/null) || fail "Caddy download checksum mismatch."
tar -C "$T" -xzf "$T/caddy.tgz" caddy && install -m 755 "$T/caddy" /usr/local/bin/caddy && rm -rf "$T"
id caddy >/dev/null 2>&1 || useradd --system --home-dir /var/lib/caddy --shell /usr/sbin/nologin caddy
install -d -o caddy -g caddy -m 750 /var/lib/caddy /var/lib/caddy/data /var/lib/caddy/config
install -d -o caddy -g caddy -m 755 /var/log/caddy

say "3/8 App user, folders and settings"
id omx >/dev/null 2>&1 || useradd --system --home-dir "$DATA" --shell /usr/sbin/nologin omx
install -d -o omx -g omx -m 750 "$DATA" "$DATA/uploads" "$DATA/.data"
install -d -m 755 "$ROOT" "$ROOT/releases"
install -d -m 750 -g omx /etc/omnexiar
umask 027
{
  grep -vE '^(POSTGRES_PASSWORD|OMX_DOMAIN|OMX_WWW|DATABASE_URL|PORT|WEB_DIST|UPLOAD_DIR|COOKIE_SECURE|APP_URL)=' "$OLD" || true
  echo "DATABASE_URL=postgresql://omnexiar:$PGPASS@127.0.0.1:5432/omnexiar"
  echo "PORT=4100"
  echo "WEB_DIST=$ROOT/current/web/dist"
  echo "UPLOAD_DIR=$DATA/uploads"
  echo "COOKIE_SECURE=1"
  echo "APP_URL=https://$DOMAIN"
} > "$ENVF"
chown root:omx "$ENVF"; chmod 640 "$ENVF"
{ echo "OMX_DOMAIN=$DOMAIN"; if [ -n "$WWW" ]; then echo "OMX_SITE=$DOMAIN, www.$DOMAIN"; else echo "OMX_SITE=$DOMAIN"; fi; } > /etc/omnexiar/caddy.env
chmod 644 /etc/omnexiar/caddy.env
umask 022
unpack; point_to "$REL"; install_units

say "4/8 Database role"
runuser -u postgres -- psql -qAt -v ON_ERROR_STOP=1 -v pw="$PGPASS" <<'SQL' >/dev/null
select format('create role omnexiar login password %L', :'pw') where not exists (select 1 from pg_roles where rolname = 'omnexiar') \gexec
select format('alter role omnexiar password %L', :'pw') \gexec
select 'create database omnexiar owner omnexiar' where not exists (select 1 from pg_database where datname = 'omnexiar') \gexec
SQL
TABLES=$(runuser -u postgres -- psql -d omnexiar -Atc "select count(*) from information_schema.tables where table_schema = 'public'")
[ "$TABLES" = 0 ] || fail "The new database already has $TABLES tables (an earlier attempt?). Nothing else was changed; the old stack is still serving."

back_to_old() {
  echo "✗ $1 — putting the old stack back."
  systemctl stop caddy omnexiar >/dev/null 2>&1 || true
  docker start "$PG_C" "$APP_C" "$CADDY_C" >/dev/null 2>&1 || true
  exit 1
}

say "5/8 Stopping the old app and copying data (the site shows an error page for about a minute)"
docker stop "$APP_C" >/dev/null
docker exec "$PG_C" pg_dump -U omnexiar -d omnexiar --format=custom > /tmp/omx-move.dump || back_to_old "Dumping the database failed"
runuser -u postgres -- pg_restore -d omnexiar --no-owner --no-acl --role=omnexiar --exit-on-error < /tmp/omx-move.dump || back_to_old "Restoring the database failed"
rm -f /tmp/omx-move.dump
U_OLD=$(docker exec "$PG_C" psql -U omnexiar -d omnexiar -Atc 'select count(*) from "User"')
U_NEW=$(runuser -u postgres -- psql -d omnexiar -Atc 'select count(*) from "User"')
M_OLD=$(docker exec "$PG_C" psql -U omnexiar -d omnexiar -Atc 'select count(*) from "Message"')
M_NEW=$(runuser -u postgres -- psql -d omnexiar -Atc 'select count(*) from "Message"')
[ "$U_OLD" = "$U_NEW" ] && [ "$M_OLD" = "$M_NEW" ] || back_to_old "The copy doesn't match ($U_NEW of $U_OLD users, $M_NEW of $M_OLD messages)"
say "Database copied ($U_NEW users, $M_NEW messages)."
docker cp "$APP_C:/data/uploads/." "$DATA/uploads/" || back_to_old "Copying uploaded files failed"
docker cp "$APP_C:/app/.data/." "$DATA/.data/" || back_to_old "Copying app data failed"
chown -R omx:omx "$DATA"
say "Files copied ($(du -sh "$DATA/uploads" | cut -f1) uploads)."

say "6/8 Starting the app"
systemctl enable --now omnexiar >/dev/null 2>&1
healthy http://127.0.0.1:4100/api/health || back_to_old "The app didn't become healthy (journalctl -u omnexiar)"

say "7/8 Moving ports 80/443 to Caddy"
docker stop "$CADDY_C" >/dev/null
docker cp "$CADDY_C:/data/." /var/lib/caddy/data/ || back_to_old "Copying the HTTPS certificates failed"
chown -R caddy:caddy /var/lib/caddy
systemctl enable --now caddy >/dev/null 2>&1 || back_to_old "Caddy didn't start (journalctl -u caddy)"
ok=0
for i in $(seq 1 30); do
  if curl -fsS --max-time 5 --resolve "$DOMAIN:443:127.0.0.1" "https://$DOMAIN/api/health" >/dev/null 2>&1; then ok=1; break; fi
  sleep 2
done
[ "$ok" = 1 ] || back_to_old "https://$DOMAIN/api/health didn't answer through Caddy"
date -u +%Y-%m-%dT%H:%MZ > /etc/omnexiar/.native
rm -f "$ROOT/incoming/$REL.tgz"
say "https://$DOMAIN now runs without Docker (release $REL)."

say "8/8 Removing Docker (after backing up its volumes)"
B=/opt/omnexiar-backups/final-docker-$(date -u +%Y%m%d-%H%M%S)
(umask 077; mkdir -p "$B")
docker stop "$PG_C" >/dev/null 2>&1 || true
for v in $(docker volume ls -q); do
  tar -C "/var/lib/docker/volumes/$v/_data" -czf "$B/volume-$v.tgz" . 2>/dev/null || true
done
cp "$OLD" "$B/env.rust"; chmod 600 "$B/env.rust"
say "Docker volumes backed up to $B"
docker ps -aq | xargs -r docker rm -f >/dev/null 2>&1 || true
systemctl disable --now docker.socket docker containerd >/dev/null 2>&1 || true
apt-get purge -y -q docker-ce docker-ce-cli docker-ce-rootless-extras docker-buildx-plugin docker-compose-plugin \
  containerd.io docker.io docker-compose-v2 docker-compose containerd runc >/dev/null 2>&1 || true
apt-get autoremove -y -q >/dev/null 2>&1 || true
rm -rf /var/lib/docker /var/lib/containerd /etc/docker "$OLD_DIR"
rm -f /etc/cron.d/docker-builder-prune /etc/cron.d/docker-image-prune /etc/apt/sources.list.d/docker.list /etc/apt/sources.list.d/docker.sources
ufw reload >/dev/null 2>&1 || true
healthy http://127.0.0.1:4100/api/health || fail "Docker removed, but the app's health check now fails — check: journalctl -u omnexiar"
command -v docker >/dev/null && say "Note: a docker command is still on the PATH." || say "Docker removed."
say "Done: https://$DOMAIN runs without Docker."
