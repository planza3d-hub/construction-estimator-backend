#!/bin/bash
# Keep the dashboard's projects API available when an auxiliary worker exits.
set -eu
if [[ $EUID == 0 ]]; then
  install -d -m 0750 -o app -g app "${STORAGE_DIR:?}"
  exec gosu app /bin/bash "$0"
fi

# Each worker owns its subprocess and backoff timer. Stop both on shutdown,
# including when Railway replaces this deployment to remount the volume.
supervise() {
  local worker=$1 child='' delay=2 started status
  trap 'if [[ -n $child ]]; then kill -TERM "$child" 2>/dev/null || true; wait "$child" || true; fi; exit 0' TERM INT
  while true; do
    started=$SECONDS
    "${worker}-service" &
    child=$!
    status=0
    wait "$child" || status=$?
    if (( SECONDS - started >= 60 )); then delay=2; fi
    echo "${worker}-service exited ($status), retrying in ${delay}s" >&2
    sleep "$delay" &
    child=$!
    wait "$child"
    if (( delay < 30 )); then delay=$((delay * 2 > 30 ? 30 : delay * 2)); fi
  done
}

children=()
stop_workers() {
  trap - TERM INT
  kill -TERM "${children[@]}" 2>/dev/null || true
  wait
}
trap 'stop_workers; exit 0' TERM INT
for worker in cad pricing estimation design marketing works planner documents visits trends support structure permit; do
  supervise "$worker" &
  children+=("$!")
done
# Only losing the primary, health-checked process warrants restarting the group.
projects-service &
primary=$!
children+=("$primary")
wait "$primary" || true
echo 'projects-service stopped, shutting down the group' >&2
stop_workers
exit 1
