#!/bin/sh
# Deploys a release built by the GitHub "Deploy" workflow with action=build, from a computer that can reach the
# server over SSH (when GitHub's runners can't). Same steps as the workflow's deploy: copy the release and
# deploy/native/ to /opt/omnexiar, then server.sh deploy (health check + automatic rollback).
#   sh deploy/native/from-mac.sh <run id> [ssh target, default root@187.7.22.86]
set -eu
RUN="${1:?usage: sh deploy/native/from-mac.sh <run id> [user@host]}"
TARGET="${2:-root@187.7.22.86}"
REPO="ihovi08/omnexiar_rust"
cd "$(dirname "$0")/../.."
NAME=$(gh api "repos/$REPO/actions/runs/$RUN/artifacts" --jq '[.artifacts[] | select(.name | startswith("release-")) | select(.expired | not)][0].name')
[ -n "$NAME" ] && [ "$NAME" != "null" ] || { echo "No release download on run $RUN (did it run with action=build?)." >&2; exit 1; }
REL="${NAME#release-}"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
echo "• downloading $NAME"
gh run download "$RUN" -R "$REPO" -n "$NAME" -D "$TMP"
[ -s "$TMP/release.tgz" ] || { echo "Download has no release.tgz." >&2; exit 1; }
echo "• copying to $TARGET"
ssh "$TARGET" 'mkdir -p /opt/omnexiar/incoming /opt/omnexiar/deploy'
scp -q "$TMP/release.tgz" "$TARGET:/opt/omnexiar/incoming/$REL.tgz"
rsync -rlt --delete deploy/native/ "$TARGET:/opt/omnexiar/deploy/"
echo "• deploying $REL"
ssh "$TARGET" "sh /opt/omnexiar/deploy/server.sh deploy $REL"
