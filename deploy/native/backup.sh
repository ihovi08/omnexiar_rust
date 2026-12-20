#!/bin/sh
# Nightly backup of Omnexiar (no Docker): Postgres dump, uploads and app data (the document-seal key), kept for 14 days
# in /opt/omnexiar-backups. Runs from /etc/cron.d/omnexiar-backup at 03:15.
set -eu
DEST="${OMX_BACKUP_DIR:-/opt/omnexiar-backups}"
KEEP_DAYS="${OMX_BACKUP_DAYS:-14}"
STAMP=$(date -u +%Y%m%d-%H%M%S)
umask 077
mkdir -p "$DEST"
runuser -u postgres -- pg_dump -d omnexiar --format=custom --compress=9 > "$DEST/db-$STAMP.dump.part"
mv "$DEST/db-$STAMP.dump.part" "$DEST/db-$STAMP.dump"
tar -C /var/lib/omnexiar -czf "$DEST/uploads-$STAMP.tgz.part" uploads
mv "$DEST/uploads-$STAMP.tgz.part" "$DEST/uploads-$STAMP.tgz"
tar -C /var/lib/omnexiar -czf "$DEST/appdata-$STAMP.tgz.part" .data
mv "$DEST/appdata-$STAMP.tgz.part" "$DEST/appdata-$STAMP.tgz"
find "$DEST" -maxdepth 1 \( -name 'db-*.dump' -o -name 'uploads-*.tgz' -o -name 'appdata-*.tgz' \) -mtime +"$KEEP_DAYS" -delete
echo "$(date -u +%FT%TZ) backup ok: db-$STAMP.dump ($(du -h "$DEST/db-$STAMP.dump" | cut -f1)), uploads-$STAMP.tgz, appdata-$STAMP.tgz, NOT copied off-site"
# Restore: runuser -u postgres -- pg_restore -d omnexiar --clean --if-exists < db-<stamp>.dump
