#!/usr/bin/env bash
# Smoke test of a running Pxna daemon, shared by the container image and the Windows package.
# The caller starts the daemon with no owner yet and a writable Library, then runs this script.
# It prints one "smoke:" line per passed check and exits non-zero at the first failure.
#
# Usage:
#   smoke-test.sh --url URL --library ID --ffmpeg CMD --video-path PATH --restart CMD [--heif-dec CMD]
#
#   --url         Base URL of the daemon, such as http://127.0.0.1:6050
#   --library     Library id that receives the test video
#   --ffmpeg      Command that runs ffmpeg, such as "docker exec pxna-smoke ffmpeg"
#   --video-path  Path of the test video as that ffmpeg sees it, in the root folder of the Library
#   --restart     Command that restarts the daemon; the script waits for the health endpoint afterwards
#   --heif-dec    Command that runs heif-dec; the check is skipped when omitted
#
# The commands are evaluated by this shell. Needs bash, curl, and jq.
set -euo pipefail

url="" library="" ffmpeg="" video_path="" restart="" heif_dec=""
while [ $# -gt 0 ]; do
    case "$1" in
        --url) url="$2" ;;
        --library) library="$2" ;;
        --ffmpeg) ffmpeg="$2" ;;
        --video-path) video_path="$2" ;;
        --restart) restart="$2" ;;
        --heif-dec) heif_dec="$2" ;;
        *) echo "unknown argument: $1" >&2; exit 2 ;;
    esac
    shift 2
done
for name in url library ffmpeg video_path restart; do
    if [ -z "${!name}" ]; then
        echo "missing --${name//_/-}" >&2
        exit 2
    fi
done

api="${url%/}/api/v1"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
username="smoke"
password="smoke-test-password"
video_name="${video_path##*/}"

fail() {
    echo "smoke: FAILED: $1" >&2
    if [ -s "$work/curl-error" ]; then
        cat "$work/curl-error" >&2
    fi
    if [ -s "$work/body" ]; then
        echo "--- last response ---" >&2
        head -c 2000 "$work/body" >&2
        echo >&2
    fi
    exit 1
}

pass() {
    echo "smoke: ok: $1"
}

# request METHOD PATH [JSON] prints the status code and leaves the body in $work/body.
request() {
    local method="$1" path="$2" data="${3:-}"
    local args=(-sS -o "$work/body" -w '%{http_code}' -X "$method" --max-time 60)
    if [ -n "${token:-}" ]; then
        args+=(-H "Authorization: Bearer $token")
    fi
    if [ -n "$data" ]; then
        args+=(-H 'Content-Type: application/json' --data "$data")
    fi
    # curl prints 000 as the status when it cannot connect.
    curl "${args[@]}" "$path" 2>"$work/curl-error" || true
}

wait_healthy() {
    local i
    for i in $(seq 1 60); do
        if [ "$(request GET "$api/health")" = 200 ] && jq -e '.result == true' "$work/body" >/dev/null 2>&1; then
            return 0
        fi
        sleep 1
    done
    return 1
}

wait_healthy || fail "the health endpoint did not answer within 60 seconds"
pass "health"

[ "$(request GET "${url%/}/")" = 200 ] || fail "the web client root did not return 200"
grep -q '<div id="root"' "$work/body" || fail "the web client root is not the SPA"
pass "web client"

credentials="$(jq -cn --arg u "$username" --arg p "$password" '{username: $u, password: $p, sessionTransport: "bearer"}')"
token=""
status="$(request POST "$api/setup" "$credentials")"
[ "$status" = 201 ] || fail "setup returned $status"
token="$(jq -r '.accessToken // empty' "$work/body")"
[ -n "$token" ] || fail "setup returned no access token"
[ "$(request GET "$api/auth/session")" = 200 ] || fail "the session of setup was not accepted"
pass "setup and session"

eval "$ffmpeg -hide_banner -loglevel error -y -f lavfi -i testsrc=duration=4:size=320x240:rate=25 -f lavfi -i sine=duration=4 -c:v mpeg4 -c:a aac -shortest \"\${video_path}\"" \
    || fail "ffmpeg could not make the test video"
status="$(request GET "$api/libraries/$library/entries/media?path=/$video_name")"
[ "$status" = 200 ] || fail "media info returned $status"
jq -e '.mediaInfo.kind == "video" and .mediaInfo.video != null' "$work/body" >/dev/null || fail "media info is not a video"
pass "media info"

# The leading slash is added inside jq: Git Bash on Windows rewrites an argument that starts with one into a Windows path.
status="$(request POST "$api/libraries/$library/video/sessions" "$(jq -cn --arg name "$video_name" '{path: ("/" + $name)}')")"
[ "$status" = 201 ] || fail "creating a video session returned $status"
playlist="$(jq -r '.session.playlistUrl' "$work/body")"
case "$playlist" in
    http://* | https://*) ;;
    /*) playlist="${url%/}$playlist" ;;
    *) fail "the video session has no playlist URL" ;;
esac
status="$(request GET "$playlist")"
[ "$status" = 200 ] || fail "the playlist returned $status"
segment="$(grep -v '^#' "$work/body" | grep -m1 . | tr -d '\r')" || true
[ -n "$segment" ] || fail "the playlist names no segment"
case "$segment" in
    http://* | https://*) ;;
    /*) segment="${url%/}$segment" ;;
    *) segment="${playlist%/*}/$segment" ;;
esac
for i in $(seq 1 30); do
    status="$(request GET "$segment")"
    [ "$status" = 200 ] && break
    sleep 2
done
[ "$status" = 200 ] || fail "the first segment returned $status"
[ -s "$work/body" ] || fail "the first segment is empty"
pass "HLS segment"

if [ -n "$heif_dec" ]; then
    eval "$heif_dec --version" >"$work/body" 2>&1 || fail "heif-dec --version failed"
    pass "heif-dec"
fi

eval "$restart" || fail "the restart command failed"
token=""
wait_healthy || fail "the health endpoint did not answer within 60 seconds after the restart"
status="$(request POST "$api/auth/login" "$credentials")"
[ "$status" = 200 ] || fail "login after the restart returned $status"
token="$(jq -r '.accessToken // empty' "$work/body")"
[ -n "$token" ] || fail "login returned no access token"
[ "$(request GET "$api/auth/session")" = 200 ] || fail "the session of login was not accepted"
pass "login after restart"

echo "smoke: all checks passed"
