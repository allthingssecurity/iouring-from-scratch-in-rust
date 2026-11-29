#!/bin/sh
# kvring-uring-basic's start-up probe, where io_uring is refused: with
# kernel.io_uring_disabled=2, and in rootless Podman (ENOSYS). It must still
# answer PING. Puts the sysctl back to 0 at the end.
cd "$(dirname "$0")"
./build.sh >/dev/null || exit 1
echo "# $(hostname -s), $(nproc) vCPUs, kernel $(uname -r), $(date -u +%F)"
T=$(realpath ../target/release)
trap "sudo sysctl -q kernel.io_uring_disabled=0" EXIT
trap "exit 1" INT TERM
try() { # $1 = label; the server is already starting
  # Wait for it: a podman run takes about 2 s to start on a fresh VM.
  for i in $(seq 1 100); do
    r=$(redis-cli -p 6403 PING 2>/dev/null) && [ "$r" = PONG ] && break
    sleep 0.1
  done
  echo "$1: PING -> $r"
  kill $! 2>/dev/null; wait $! 2>/dev/null
}
echo "== kernel.io_uring_disabled=0"
$T/kvring-uring-basic 127.0.0.1:6403 & try "sysctl 0"
echo "== kernel.io_uring_disabled=2"
sudo sysctl -q kernel.io_uring_disabled=2
$T/kvring-uring-basic 127.0.0.1:6403 & try "sysctl 2"
sudo sysctl -q kernel.io_uring_disabled=0
if command -v podman >/dev/null; then
  echo "== rootless Podman, default seccomp profile"
  podman run --rm --network host -v $T:/b:ro docker.io/library/ubuntu:24.04 \
    timeout 20 /b/kvring-uring-basic 127.0.0.1:6403 & try "podman"
fi
