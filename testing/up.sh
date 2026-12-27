#!/usr/bin/env bash
# Brings the shared test homeserver up. There is one per machine (compose project
# `lattice-testing`) but one `testing/data` per worktree: `docker compose up` from another
# worktree would recreate the containers on that worktree's empty data. So this runs in the
# worktree the existing containers come from, and in this one only when there are none.
#   testing/up.sh          the main stack (setup.sh, then up)
#   testing/up.sh --where  only prints the testing/ directory that owns the server
set -euo pipefail
cd "$(dirname "$0")"
# postgres holds the shared login database and is the container that is never recreated.
owner=$(docker ps -a --filter label=com.docker.compose.project=lattice-testing \
  --filter label=com.docker.compose.service=postgres \
  --format '{{.Label "com.docker.compose.project.working_dir"}}' | head -n1)
owner=${owner:-$PWD}
if [ ! -f "$owner/docker-compose.yml" ]; then
  echo "up.sh: the test server belongs to $owner, which is gone. Its login database is still in" \
    "the volume lattice-testing_pgdata: decide what to keep before recreating it." >&2
  exit 1
fi
if [ "${1:-}" = --where ]; then
  echo "$owner"
  exit 0
fi
cd "$owner"
./setup.sh
docker compose up -d
