#!/bin/bash
# Run all project workers together. Stop the group on a failed worker so
# Railway can restart it. The mounted directory starts out owned by root.
set -eu
if [[ $EUID == 0 ]]; then
  install -d -m 0750 -o app -g app "${STORAGE_DIR:?}"
  exec gosu app /bin/bash "$0"
fi

children=()
stop_workers() {
  trap - TERM INT
  kill -TERM "${children[@]}" 2>/dev/null || true
  wait
}
trap 'stop_workers; exit 0' TERM INT
for worker in cad pricing estimation design marketing works planner documents visits trends support structure permit projects; do
  "${worker}-service" &
  children+=("$!")
done
wait -n || true
echo 'A project worker stopped, shutting down the group' >&2
stop_workers
exit 1
