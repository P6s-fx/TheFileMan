#!/bin/sh
# Pull the new image and restart. CI's deploy key can run only this script
# (a forced command in ~/.ssh/authorized_keys). The one argument CI may pass is
# the image tag to run: a commit SHA, or "latest". Running it again with an
# older SHA rolls back.
set -eu
cd "$(dirname "$0")"

tag="${SSH_ORIGINAL_COMMAND:-${1:-latest}}"
case "$tag" in
  latest) ;;
  *)
    if ! printf '%s' "$tag" | grep -Eq '^[0-9a-f]{7,40}$'; then
      echo "refusing tag: $tag" >&2
      exit 2
    fi
    ;;
esac
export P6U_TAG="$tag"

docker compose pull --quiet
docker compose up -d --remove-orphans
docker image prune -f >/dev/null
echo "running ghcr.io/p6s-fx/p6-updates:$tag"
docker compose ps
