"""Tests of the parts of smoke_test.py that run without a daemon."""

import unittest

from smoke_test import compose_environment, env_file


class ComposeSettingsTest(unittest.TestCase):
    def test_settings_win_over_the_callers_environment(self) -> None:
        # The release workflow sets PXNA_VERSION for its own steps, and compose prefers it to .env.
        caller = {"PXNA_VERSION": "dev-run-12", "COMPOSE_PROJECT_NAME": "other", "DOCKER_HOST": "unix:///run/docker.sock"}
        settings = {"COMPOSE_PROJECT_NAME": "pxna-smoke-1", "PXNA_VERSION": "smoke-1"}
        environment = compose_environment(settings, caller)
        self.assertEqual(environment["PXNA_VERSION"], "smoke-1")
        self.assertEqual(environment["COMPOSE_PROJECT_NAME"], "pxna-smoke-1")
        self.assertEqual(environment["DOCKER_HOST"], "unix:///run/docker.sock")
        self.assertEqual(caller["PXNA_VERSION"], "dev-run-12")

    def test_env_file_holds_one_setting_per_line(self) -> None:
        self.assertEqual(env_file({"PXNA_VERSION": "smoke-1", "PXNA_PORT": "6050"}), "PXNA_VERSION=smoke-1\nPXNA_PORT=6050\n")


if __name__ == "__main__":
    unittest.main()
