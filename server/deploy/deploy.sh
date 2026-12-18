#!/bin/sh
# Run a given image of p6-updates, check it answers, and roll back if not.
#
# CI's deploy key can run only this script (a forced command in
# ~/.ssh/authorized_keys); the one argument it may pass is the image tag:
# a commit SHA, or "latest". By hand:  ./deploy.sh <sha>   (an older SHA rolls back)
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

port="$(sed -n 's/^P6U_PORT=//p' .env | tail -1)"
port="${port:-8840}"
prev="$(cat .deployed-tag 2>/dev/null || echo latest)"
mkdir -p data

run() {
  P6U_TAG="$1" docker compose pull --quiet
  P6U_TAG="$1" docker compose up -d --remove-orphans
}

healthy() {
  i=0
  while [ "$i" -lt 20 ]; do
    if curl -fsS --max-time 3 "http://127.0.0.1:${port}/healthz" >/dev/null 2>&1; then return 0; fi
    i=$((i + 1))
    sleep 2
  done
  return 1
}

echo "deploying ghcr.io/p6s-fx/p6-updates:$tag (now running: $prev)"
run "$tag"
if healthy; then
  printf '%s\n' "$tag" > .deployed-tag
  docker image prune -f >/dev/null
  echo "healthy on $tag"
  exit 0
fi

echo "!! $tag did not answer on 127.0.0.1:${port}/healthz: rolling back to $prev" >&2
docker compose logs --tail=40 p6-updates >&2 || true
if [ "$prev" = "$tag" ]; then
  echo "no earlier version to roll back to" >&2
  exit 2
fi
run "$prev"
if healthy; then
  echo "rolled back to $prev (healthy); deploy of $tag FAILED" >&2
  exit 1
fi
echo "rollback to $prev is unhealthy too: check 'docker compose logs p6-updates'" >&2
exit 2
