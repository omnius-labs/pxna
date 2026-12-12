#!/usr/bin/env python3
"""Smoke test of a Pxna distribution, run by the release workflow against each build before it is published.

    smoke_test.py docker --bundle FILE --image REF [--work-dir DIR] [--bind ADDR] [--host HOST] [--port PORT]
    smoke_test.py windows --package DIR

`docker` unpacks the compose bundle into a new directory, edits its configuration before starting the image with
pxna.sh and checks another edit after restart. `windows` runs the daemon of an unpacked Windows
package from its folder. Both then run the same checks against the daemon, which starts with no owner and a
writable "contents" Library, print one "smoke:" line per passed check, print the daemon's log on a failure, and
always stop the daemon. `docker` also removes the containers, the image tag, and the directory it created;
`windows` leaves its logs and the test video in the package folder, which is an unpacked copy.

The Docker host has to see the work directory, which holds the bind mounts. When the Docker host is another
machine, pass a work directory it shares, --bind 0.0.0.0, and --host with its address.

Needs Python 3.12 or later and nothing outside the standard library.
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request
import uuid
from collections.abc import Callable, Iterator, Mapping
from contextlib import contextmanager
from dataclasses import dataclass
from pathlib import Path

IMAGE_REPOSITORY = "ghcr.io/omnius-labs/pxna"
LIBRARY = "contents"
VIDEO_NAME = "smoke-test.mp4"
USERNAME = "smoke"
PASSWORD = "smoke-test-password"
HEALTH_TIMEOUT_SECONDS = 60
SEGMENT_ATTEMPTS = 30


class SmokeFailure(Exception):
    """A check failed; the message says which."""


def passed(name: str) -> None:
    print(f"smoke: ok: {name}", flush=True)


@dataclass
class Response:
    status: int
    body: bytes

    def json(self) -> dict:
        try:
            return json.loads(self.body)
        except ValueError as error:
            raise SmokeFailure(f"the response is not JSON: {self.body[:200]!r}") from error


class Client:
    """Talks to the daemon's REST API, keeping the access token of the session."""

    def __init__(self, base_url: str) -> None:
        self.base_url = base_url.rstrip("/")
        self.api = f"{self.base_url}/api/v1"
        self.token: str | None = None
        self.last: Response | None = None

    def url(self, path_or_url: str) -> str:
        return urllib.parse.urljoin(self.base_url + "/", path_or_url)

    def request(self, method: str, path_or_url: str, body: dict | None = None) -> Response:
        headers = {}
        data = None
        if self.token:
            headers["Authorization"] = f"Bearer {self.token}"
        if body is not None:
            headers["Content-Type"] = "application/json"
            data = json.dumps(body).encode()
        request = urllib.request.Request(self.url(path_or_url), data=data, headers=headers, method=method)
        try:
            with urllib.request.urlopen(request, timeout=60) as response:
                self.last = Response(response.status, response.read())
        except urllib.error.HTTPError as error:
            self.last = Response(error.code, error.read())
        except (urllib.error.URLError, OSError) as error:
            # Status 0 stands for a daemon that cannot be reached.
            self.last = Response(0, str(error).encode())
        return self.last

    def wait_healthy(self) -> None:
        deadline = time.monotonic() + HEALTH_TIMEOUT_SECONDS
        while time.monotonic() < deadline:
            response = self.request("GET", f"{self.api}/health")
            if response.status == 200:
                try:
                    if json.loads(response.body).get("result") is True:
                        return
                except ValueError:
                    pass
            time.sleep(1)
        raise SmokeFailure(f"the health endpoint did not answer within {HEALTH_TIMEOUT_SECONDS} seconds")

    def sign_in(self, path: str, expected_status: int) -> None:
        self.token = None
        credentials = {"username": USERNAME, "password": PASSWORD, "sessionTransport": "bearer"}
        response = self.request("POST", f"{self.api}/{path}", credentials)
        if response.status != expected_status:
            raise SmokeFailure(f"{path} returned {response.status}")
        token = response.json().get("accessToken")
        if not token:
            raise SmokeFailure(f"{path} returned no access token")
        self.token = token
        response = self.request("GET", f"{self.api}/auth/session")
        if response.status != 200:
            raise SmokeFailure(f"the session of {path} was not accepted: {response.status}")


@dataclass
class Daemon:
    """What the checks need from a running distribution."""

    base_url: str
    make_video: Callable[[], None]
    restart: Callable[[], None]
    heif_dec_version: Callable[[], None] | None
    library_names: tuple[str, str] | None = None


def run_checks(daemon: Daemon) -> None:
    client = Client(daemon.base_url)
    try:
        check_daemon(daemon, client)
    except SmokeFailure:
        if client.last is not None and client.last.body:
            print("--- last response ---", file=sys.stderr)
            print(client.last.body[:2000].decode(errors="replace"), file=sys.stderr, flush=True)
        raise


def check_library_name(client: Client, name: str) -> None:
    response = client.request("GET", f"{client.api}/libraries/{LIBRARY}")
    if response.status != 200 or response.json().get("library", {}).get("name") != name:
        raise SmokeFailure(f"expected the configured library name {name!r}")
    passed(f"configured library name: {name}")


def check_daemon(daemon: Daemon, client: Client) -> None:
    client.wait_healthy()
    passed("health")

    response = client.request("GET", "/")
    if response.status != 200:
        raise SmokeFailure(f"the web client root returned {response.status}")
    if b'<div id="root"' not in response.body:
        raise SmokeFailure("the web client root is not the SPA")
    passed("web client")

    client.sign_in("setup", 201)
    passed("setup and session")
    if daemon.library_names:
        check_library_name(client, daemon.library_names[0])

    daemon.make_video()
    query = urllib.parse.urlencode({"path": f"/{VIDEO_NAME}"})
    response = client.request("GET", f"{client.api}/libraries/{LIBRARY}/entries/media?{query}")
    if response.status != 200:
        raise SmokeFailure(f"media info returned {response.status}")
    media_info = response.json().get("mediaInfo") or {}
    if media_info.get("kind") != "video" or media_info.get("video") is None:
        raise SmokeFailure("media info is not a video")
    passed("media info")

    response = client.request("POST", f"{client.api}/libraries/{LIBRARY}/video/sessions", {"path": f"/{VIDEO_NAME}"})
    if response.status != 201:
        raise SmokeFailure(f"creating a video session returned {response.status}")
    playlist = (response.json().get("session") or {}).get("playlistUrl")
    if not playlist:
        raise SmokeFailure("the video session has no playlist URL")
    playlist = client.url(playlist)
    response = client.request("GET", playlist)
    if response.status != 200:
        raise SmokeFailure(f"the playlist returned {response.status}")
    lines = [line.strip() for line in response.body.decode(errors="replace").splitlines()]
    segment = next((line for line in lines if line and not line.startswith("#")), None)
    if segment is None:
        raise SmokeFailure("the playlist names no segment")
    segment = urllib.parse.urljoin(playlist, segment)
    # The transcoder writes the first segment a little after the playlist appears.
    for _ in range(SEGMENT_ATTEMPTS):
        response = client.request("GET", segment)
        if response.status == 200:
            break
        time.sleep(2)
    if response.status != 200:
        raise SmokeFailure(f"the first segment returned {response.status}")
    if not response.body:
        raise SmokeFailure("the first segment is empty")
    passed("HLS segment")

    if daemon.heif_dec_version is not None:
        daemon.heif_dec_version()
        passed("heif-dec")

    daemon.restart()
    client.token = None
    try:
        client.wait_healthy()
    except SmokeFailure as error:
        raise SmokeFailure(f"after the restart, {error}") from error
    client.sign_in("auth/login", 200)
    passed("login after restart")
    if daemon.library_names:
        check_library_name(client, daemon.library_names[1])


def run(args: list[str], cwd: Path | None = None, what: str | None = None, env: dict[str, str] | None = None) -> None:
    """Runs a command whose output goes to this script's output, failing the check when it fails."""
    result = subprocess.run(args, cwd=cwd, env=env, check=False)
    if result.returncode != 0:
        raise SmokeFailure(f"{what or args[0]} failed with status {result.returncode}")


def ffmpeg_test_video_args(output: str) -> list[str]:
    return [
        "-hide_banner", "-loglevel", "error", "-y",
        "-f", "lavfi", "-i", "testsrc=duration=4:size=320x240:rate=25",
        "-f", "lavfi", "-i", "sine=duration=4",
        "-c:v", "mpeg4", "-c:a", "aac", "-shortest", output,
    ]


# --- docker ---------------------------------------------------------------------------------------------------------


def env_file(settings: dict[str, str]) -> str:
    """Returns the content of the .env that holds `settings`."""
    return "".join(f"{name}={value}\n" for name, value in settings.items())


def compose_environment(settings: dict[str, str], environ: Mapping[str, str] | None = None) -> dict[str, str]:
    """Returns the environment for the compose commands: the caller's, with `settings` over it.

    Compose prefers the environment to .env, so a variable such as PXNA_VERSION that the release workflow sets for
    its own steps would otherwise choose another image than the one under test.
    """
    return {**(os.environ if environ is None else environ), **settings}


def unpack_bundle(bundle: Path, directory: Path) -> None:
    with tarfile.open(bundle) as archive:
        archive.extractall(directory, filter="tar")
    script = directory / "pxna.sh"
    if not script.is_file() or not os.access(script, os.X_OK):
        raise SmokeFailure("the bundle has no executable pxna.sh")


@contextmanager
def docker_daemon(args: argparse.Namespace) -> Iterator[tuple[Daemon, Callable[[], None]]]:
    work_root = Path(args.work_dir).resolve() if args.work_dir else None
    if work_root is not None:
        work_root.mkdir(parents=True, exist_ok=True)
    work = Path(tempfile.mkdtemp(prefix="pxna-smoke-", dir=work_root))
    bundle_dir = work / "bundle"
    contents = work / "contents"
    bundle_dir.mkdir()
    contents.mkdir()
    tag = f"smoke-{uuid.uuid4().hex[:12]}"
    image = f"{IMAGE_REPOSITORY}:{tag}"
    settings = {
        "COMPOSE_PROJECT_NAME": f"pxna-{tag}",
        "PXNA_VERSION": tag,
        "PXNA_CONTENTS_DIR": str(contents),
        "PXNA_UID": str(os.getuid()),
        "PXNA_GID": str(os.getgid()),
        "PXNA_BIND": args.bind,
        "PXNA_PORT": str(args.port),
    }
    env = compose_environment(settings)
    started = False
    try:
        unpack_bundle(Path(args.bundle), bundle_dir)
        template = bundle_dir / "config.toml.example"
        if not template.is_file():
            raise SmokeFailure("the bundle has no config.toml.example")
        config = bundle_dir / "config.toml"
        names = ("Before first start", "After restart")
        example = template.read_bytes()
        first, second = (example.replace(b'name = "Contents"', f'name = "{name}"'.encode(), 1) for name in names)
        config.write_bytes(first)

        def restart() -> None:
            if config.read_bytes() != first:
                raise SmokeFailure("start changed config.toml")
            # Editors often save by replacing the file, which changes the inode of the bind source.
            replacement = config.with_suffix(".new")
            replacement.write_bytes(second)
            replacement.replace(config)
            run(["./pxna.sh", "restart"], cwd=bundle_dir, what="./pxna.sh restart", env=env)

        run(["docker", "tag", args.image, image], what="tagging the image")
        (bundle_dir / ".env").write_text(env_file(settings))

        def compose_exec(*command: str) -> list[str]:
            return ["docker", "compose", "exec", "-T", "pxna", *command]

        def logs() -> None:
            print("--- container log ---", file=sys.stderr, flush=True)
            subprocess.run(
                ["docker", "compose", "logs", "--no-color"], cwd=bundle_dir, env=env, check=False, stdout=sys.stderr
            )

        daemon = Daemon(
            base_url=f"http://{args.host}:{args.port}",
            make_video=lambda: run(
                compose_exec("ffmpeg", *ffmpeg_test_video_args(f"/libraries/contents/{VIDEO_NAME}")),
                cwd=bundle_dir,
                what="ffmpeg making the test video",
                env=env,
            ),
            restart=restart,
            library_names=names,
            heif_dec_version=lambda: run(
                compose_exec("heif-dec", "--version"), cwd=bundle_dir, what="heif-dec --version", env=env
            ),
        )
        started = True
        try:
            run(["./pxna.sh", "start"], cwd=bundle_dir, what="./pxna.sh start", env=env)
        except SmokeFailure:
            logs()
            raise
        yield daemon, logs
        if config.read_bytes() != second:
            raise SmokeFailure("restart changed config.toml")
        passed("config.toml preserved")
    finally:
        if started:
            subprocess.run(["./pxna.sh", "stop"], cwd=bundle_dir, env=env, check=False)
        subprocess.run(["docker", "image", "rm", image], check=False, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        shutil.rmtree(work, ignore_errors=True)


def smoke_docker(args: argparse.Namespace) -> None:
    with docker_daemon(args) as (daemon, logs):
        try:
            run_checks(daemon)
        except SmokeFailure:
            logs()
            raise


# --- windows --------------------------------------------------------------------------------------------------------


class WindowsDaemon:
    """Runs pxna-daemon.exe of an unpacked package with the package folder as its configuration directory."""

    def __init__(self, package: Path) -> None:
        self.package = package
        self.executable = package / "pxna-daemon.exe"
        self.stdout = package / "smoke.stdout.log"
        self.stderr = package / "smoke.stderr.log"
        self.process: subprocess.Popen | None = None

    def start(self) -> None:
        self.prepare_config()
        with self.stdout.open("ab") as stdout, self.stderr.open("ab") as stderr:
            self.process = subprocess.Popen(
                [str(self.executable), "start", "--config-dir", "."], cwd=self.package, stdout=stdout, stderr=stderr
            )

    def prepare_config(self) -> None:
        """Writes the configuration the tray writes on the first start, with a Library this test may read.

        The daemon finds the bundled web output and ffmpeg from its distribution, so the file names neither.
        """
        config = self.package / "config.toml"
        if config.exists():
            return
        (self.package / "library").mkdir(exist_ok=True)
        config.write_text(
            '[core]\nlisten_addr = "127.0.0.1:6050"\nstate_dir = "state"\n\n'
            "[logging]\nlevel = \"info\"\njson = false\n\n"
            '[[libraries]]\nid = "contents"\nname = "Contents"\npath = "library"\nreadonly = false\n',
            encoding="utf-8",
        )

    def stop(self) -> None:
        if self.process is not None and self.process.poll() is None:
            self.process.kill()
            self.process.wait(timeout=30)
        self.process = None

    def restart(self) -> None:
        self.stop()
        time.sleep(1)
        self.start()

    def make_video(self) -> None:
        ffmpeg = self.package / "ffmpeg" / "ffmpeg.exe"
        output = self.package / "library" / VIDEO_NAME
        run([str(ffmpeg), *ffmpeg_test_video_args(str(output))], what="ffmpeg making the test video")

    def logs(self) -> None:
        for name, path in (("stdout", self.stdout), ("stderr", self.stderr)):
            print(f"--- {name} ---", file=sys.stderr, flush=True)
            if path.exists():
                print(path.read_text(errors="replace"), file=sys.stderr, flush=True)


def smoke_windows(args: argparse.Namespace) -> None:
    package = Path(args.package).resolve()
    windows = WindowsDaemon(package)
    if not windows.executable.is_file():
        raise SmokeFailure(f"{windows.executable} does not exist")
    # The package bundles no heif-dec, so that check is left out.
    daemon = Daemon(
        base_url="http://127.0.0.1:6050",
        make_video=windows.make_video,
        restart=windows.restart,
        heif_dec_version=None,
    )
    windows.start()
    try:
        run_checks(daemon)
    except SmokeFailure:
        windows.logs()
        raise
    finally:
        windows.stop()


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    commands = parser.add_subparsers(dest="command", required=True)

    docker = commands.add_parser("docker", help="run the image from the compose bundle with pxna.sh")
    docker.add_argument("--bundle", required=True, help="the compose bundle, pxna-<version>-compose.tar.gz")
    docker.add_argument("--image", required=True, help="the image to test, such as pxna:local or a digest reference")
    docker.add_argument("--work-dir", help="where to create the test directory; the default is the system's temporary directory")
    docker.add_argument("--bind", default="127.0.0.1", help="PXNA_BIND, the address the port is published on")
    docker.add_argument("--host", default="127.0.0.1", help="the host the checks connect to")
    docker.add_argument("--port", type=int, default=6050, help="PXNA_PORT, the published port")
    docker.set_defaults(handler=smoke_docker)

    windows = commands.add_parser("windows", help="run the daemon of an unpacked Windows package")
    windows.add_argument("--package", required=True, help="the folder that holds pxna-daemon.exe")
    windows.set_defaults(handler=smoke_windows)

    args = parser.parse_args(argv)
    try:
        args.handler(args)
    except SmokeFailure as error:
        print(f"smoke: FAILED: {error}", file=sys.stderr, flush=True)
        return 1
    print("smoke: all checks passed", flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
