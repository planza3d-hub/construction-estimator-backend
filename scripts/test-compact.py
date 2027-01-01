"""Exercise the compact entrypoint with disposable workers, no database or network."""
from pathlib import Path
import os
import signal
import subprocess
import tempfile
import time
import unittest

ENTRYPOINT = Path(__file__).resolve().parents[1] / 'backend/start-compact.sh'
WORKERS = 'cad pricing estimation design marketing works planner documents visits trends support structure permit projects'.split()


def wait_until(predicate):
    deadline = time.monotonic() + 9
    while not predicate():
        if time.monotonic() > deadline:
            raise AssertionError('Timed out waiting for worker lifecycle')
        time.sleep(0.05)


class Compact(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        for worker in WORKERS:
            script = self.root / (worker + '-service')
            script.write_text(f'#!/bin/bash\necho $$ >> "{worker}.pid"\nexec sleep 60\n')
            script.chmod(0o700)
        # Skip only the Docker volume setup when running as root in CI.
        launcher = ENTRYPOINT.read_text().replace('if [[ $EUID == 0 ]]; then', 'if false; then')
        self.process = subprocess.Popen(['bash', '-c', launcher], cwd=self.root,
            env=dict(os.environ, PATH=str(self.root) + os.pathsep + os.environ['PATH']),
            start_new_session=True)
        self.addCleanup(self.stop)
        wait_until(lambda: all(self.pids(w) for w in WORKERS))

    def pids(self, worker):
        path = self.root / (worker + '.pid')
        return list(map(int, path.read_text().splitlines())) if path.exists() else []

    def stop(self):
        if self.process.poll() is None:
            self.process.terminate()
        try:
            self.process.wait(timeout=5)
        finally:
            try:
                os.killpg(self.process.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass

    def test_failed_auxiliary_worker_restarts_without_stopping_dashboard(self):
        primary = self.pids('projects')[0]
        os.kill(self.pids('trends')[0], signal.SIGKILL)
        wait_until(lambda: len(self.pids('trends')) == 2)
        self.assertEqual(self.pids('projects'), [primary])
        for name in WORKERS:
            os.kill(self.pids(name)[-1], 0)
        self.process.terminate()
        self.assertEqual(self.process.wait(timeout=5), 0)
        for name in WORKERS:
            with self.assertRaises(ProcessLookupError):
                os.kill(self.pids(name)[-1], 0)

    def test_failed_primary_signals_railway_to_restart(self):
        os.kill(self.pids('projects')[0], signal.SIGTERM)
        self.assertEqual(self.process.wait(timeout=5), 1)


if __name__ == '__main__':
    unittest.main()
