"""Tests of pxna.sh, the operator's script of the compose bundle, with fake docker and git commands."""

import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent.parent / "pxna.sh"
SUBCOMMANDS = ["start", "update", "restart", "stop", "logs"]

# Records the working directory and the arguments of each call, and fails when FAIL_ON matches the arguments.
FAKE_COMMAND = """#!/bin/sh
echo "$(pwd)|$(basename "$0") $*" >> "$CALLS"
case " $* " in *" $FAIL_ON "*) exit 3 ;; esac
exit 0
"""


@unittest.skipIf(os.name == "nt", "pxna.sh runs on POSIX systems")
class PxnaShTest(unittest.TestCase):
    def setUp(self) -> None:
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        root = Path(temporary.name).resolve()
        # A copy of the script alone, as in the compose bundle.
        self.bundle = root / "bundle"
        self.bundle.mkdir()
        shutil.copy2(SCRIPT, self.bundle / "pxna.sh")
        (self.bundle / "config.toml").touch()
        bin_dir = root / "bin"
        bin_dir.mkdir()
        for name in ["docker", "git"]:
            fake = bin_dir / name
            fake.write_text(FAKE_COMMAND)
            fake.chmod(0o755)
        self.calls = root / "calls"
        self.elsewhere = root / "elsewhere"
        self.elsewhere.mkdir()
        self.env = {**os.environ, "PATH": f"{bin_dir}{os.pathsep}{os.environ['PATH']}", "CALLS": str(self.calls), "FAIL_ON": "never"}

    def run_script(self, *args: str, fail_on: str = "never") -> subprocess.CompletedProcess:
        # Run from another directory: the script works in its own.
        return subprocess.run(
            [str(self.bundle / "pxna.sh"), *args],
            cwd=self.elsewhere,
            env={**self.env, "FAIL_ON": fail_on},
            capture_output=True,
            text=True,
            check=False,
        )

    def recorded(self) -> list[str]:
        if not self.calls.exists():
            return []
        return [line.split("|", 1)[1] for line in self.calls.read_text().splitlines()]

    def recorded_directories(self) -> set[str]:
        return {line.split("|", 1)[0] for line in self.calls.read_text().splitlines()}

    def test_usage_without_a_subcommand_or_with_an_unknown_one(self) -> None:
        for args in [[], ["frobnicate"], ["build"]]:
            with self.subTest(args=args):
                result = self.run_script(*args)
                self.assertEqual(result.returncode, 2)
                for subcommand in SUBCOMMANDS:
                    self.assertRegex(result.stderr, rf"(?m)^  {subcommand} ")
                self.assertIn("--build", result.stderr)
                self.assertEqual(self.recorded(), [])
        self.assertIn("unknown command: frobnicate", self.run_script("frobnicate").stderr)

    def test_each_subcommand_runs_its_compose_command_in_the_script_directory(self) -> None:
        expected = {
            ("start",): ["docker compose up -d"],
            ("start", "--wait"): ["docker compose up -d --wait"],
            ("update",): ["docker compose pull", "docker compose up -d"],
            ("update", "--wait"): ["docker compose pull", "docker compose up -d --wait"],
            ("restart",): ["docker compose restart pxna"],
            ("restart", "-t", "5"): ["docker compose restart -t 5 pxna"],
            ("stop",): ["docker compose down"],
            ("stop", "-v"): ["docker compose down -v"],
            ("logs",): ["docker compose logs -f pxna"],
            ("logs", "--tail", "10"): ["docker compose logs -f --tail 10 pxna"],
        }
        for args, calls in expected.items():
            with self.subTest(args=args):
                self.calls.unlink(missing_ok=True)
                result = self.run_script(*args)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(self.recorded(), calls)
                self.assertEqual(self.recorded_directories(), {str(self.bundle)})

    def test_only_commands_that_start_the_daemon_need_config(self) -> None:
        (self.bundle / "config.toml").unlink()
        (self.elsewhere / "config.toml").touch()
        (self.bundle / "Dockerfile").touch()
        (self.bundle / "compose.build.yaml").touch()
        for args in [["start"], ["start", "--build"], ["restart"], ["update"]]:
            with self.subTest(args=args):
                result = self.run_script(*args)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("cp config.toml.example config.toml", result.stderr)
                self.assertEqual(self.recorded(), [])
                self.assertFalse((self.bundle / "config.toml").exists())
        for command in ["stop", "logs"]:
            self.assertEqual(self.run_script(command).returncode, 0)
        self.assertEqual(self.recorded(), ["docker compose down", "docker compose logs -f pxna"])

    def test_update_stops_when_the_pull_fails(self) -> None:
        result = self.run_script("update", fail_on="pull")
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(self.recorded(), ["docker compose pull"])

    def test_start_build_needs_a_clone(self) -> None:
        result = self.run_script("start", "--build")
        self.assertEqual(result.returncode, 1)
        self.assertIn("start --build needs a clone of the repository", result.stderr)
        self.assertEqual(self.recorded(), [])

    def test_start_build_initializes_the_submodules_and_builds_with_the_override_when_it_exists(self) -> None:
        (self.bundle / "Dockerfile").touch()
        (self.bundle / "compose.build.yaml").touch()
        files = "-f compose.yaml -f compose.build.yaml"
        result = self.run_script("start", "--build")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(
            self.recorded(),
            ["git submodule update --init --recursive", f"docker compose {files} up --build -d"],
        )

        self.calls.unlink()
        (self.bundle / "compose.override.yaml").touch()
        result = self.run_script("start", "--build", "--wait")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(
            self.recorded(),
            [
                "git submodule update --init --recursive",
                f"docker compose {files} -f compose.override.yaml up --build -d --wait",
            ],
        )
        self.assertEqual(self.recorded_directories(), {str(self.bundle)})

    def test_start_takes_build_at_any_position_and_keeps_the_other_arguments(self) -> None:
        (self.bundle / "Dockerfile").touch()
        (self.bundle / "compose.build.yaml").touch()
        for args in [
            ["--build", "--wait", "--wait-timeout", "5"],
            ["--wait", "--build", "--wait-timeout", "5"],
            ["--wait", "--wait-timeout", "5", "--build"],
        ]:
            with self.subTest(args=args):
                self.calls.unlink(missing_ok=True)
                result = self.run_script("start", *args)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(
                    self.recorded(),
                    [
                        "git submodule update --init --recursive",
                        "docker compose -f compose.yaml -f compose.build.yaml up --build -d --wait --wait-timeout 5",
                    ],
                )

    def test_start_build_stops_when_the_submodules_fail(self) -> None:
        (self.bundle / "Dockerfile").touch()
        (self.bundle / "compose.build.yaml").touch()
        result = self.run_script("start", "--build", fail_on="submodule")
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(self.recorded(), ["git submodule update --init --recursive"])


if __name__ == "__main__":
    unittest.main()
