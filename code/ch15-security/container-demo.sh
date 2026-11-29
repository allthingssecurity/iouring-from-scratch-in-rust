#!/bin/sh
# io_uring inside containers: ringprobe under Docker's and Podman's default
# seccomp profiles and with seccomp=unconfined; then PostgreSQL 18 with
# io_method=io_uring and MariaDB 10.11 in Docker. Stops the Docker daemon at
# the end so it costs the other benchmarks on the VM nothing.
cd "$(dirname "$0")"
./build.sh >/dev/null || exit 1
echo "# $(hostname -s), $(nproc) vCPUs, kernel $(uname -r), $(date -u +%F)"
dpkg -s docker.io podman >/dev/null 2>&1 ||
  sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -qq docker.io podman \
    >/dev/null 2>&1
cleanup() {
  sudo docker rm -f ch15-pg ch15-maria >/dev/null 2>&1
  sudo systemctl disable --now docker.socket docker >/dev/null 2>&1
}
trap cleanup EXIT
trap "exit 1" INT TERM
# A fresh database image sets itself up with a temporary server before the
# real one starts; on a busy 1 GB e2-micro that outlasted a fixed 8 or 15 s
# wait. Wait (up to 3 minutes) until the container has exited, or LINE is
# in its log and CHECK succeeds.
ready() { # name line check...
  n=$1; l=$2; shift 2
  for i in $(seq 1 180); do
    [ "$(sudo docker inspect -f "{{.State.Status}}" $n)" = exited ] && return
    sudo docker logs $n 2>&1 | grep -q "$l" && "$@" >/dev/null 2>&1 && return
    sleep 1
  done
}
sudo systemctl start docker
sudo docker --version; podman --version
B=$(realpath ../target/release)
IMG=docker.io/library/ubuntu:24.04
# The releases the chapter shows; the floating tags (18, 10.11) move on.
PGI=postgres:18.7; MDI=mariadb:10.11.19
sudo docker pull -q $IMG >/dev/null; podman pull -q $IMG >/dev/null
echo "== docker run (default seccomp profile)"
sudo docker run --rm -v $B:/b:ro $IMG /b/ringprobe
echo "== docker run --security-opt seccomp=unconfined"
sudo docker run --rm --security-opt seccomp=unconfined -v $B:/b:ro $IMG /b/ringprobe
echo "== podman run, rootless (default seccomp profile)"
podman run --rm -v $B:/b:ro $IMG /b/ringprobe
echo "== podman run --security-opt seccomp=unconfined"
podman run --rm --security-opt seccomp=unconfined -v $B:/b:ro $IMG /b/ringprobe
echo "== PostgreSQL 18 in Docker, -c io_method=io_uring, default profile"
sudo docker pull -q $PGI >/dev/null
sudo docker run -d --name ch15-pg -e POSTGRES_PASSWORD=ch15 $PGI \
  -c io_method=io_uring >/dev/null
ready ch15-pg "init process complete" \
  sudo docker exec -u postgres ch15-pg pg_isready -q
sudo docker logs ch15-pg 2>&1 | grep -E "FATAL|ERROR|HINT|ready to accept|io_uring" |
  cut -c1-150 | head -8
echo "state: $(sudo docker inspect -f "{{.State.Status}} exit={{.State.ExitCode}}" ch15-pg)"
sudo docker rm -f ch15-pg >/dev/null
echo "== the same with seccomp=unconfined"
sudo docker run -d --name ch15-pg --security-opt seccomp=unconfined \
  -e POSTGRES_PASSWORD=ch15 $PGI -c io_method=io_uring >/dev/null
ready ch15-pg "init process complete" \
  sudo docker exec -u postgres ch15-pg pg_isready -q
sudo docker logs ch15-pg 2>&1 | grep -E "FATAL|ERROR|HINT|ready to accept" |
  tail -2 | cut -c1-150
sudo docker exec -u postgres ch15-pg psql -X -t -A -c "SELECT version()" | cut -c1-40
sudo docker exec -u postgres ch15-pg psql -X -t -A -c "SHOW io_method"
sudo docker rm -f ch15-pg >/dev/null
echo "== MariaDB 10.11 in Docker, default profile"
sudo docker pull -q $MDI >/dev/null
sudo docker run -d --name ch15-maria -e MARIADB_ROOT_PASSWORD=ch15 $MDI \
  >/dev/null
ready ch15-maria "init process done" \
  sudo docker exec ch15-maria mariadb -pch15 -e "SELECT 1"
sudo docker logs ch15-maria 2>&1 | grep -i -E "uring|aio|Server version|ready for" |
  cut -c1-170 | head -8
sudo docker exec ch15-maria mariadb -pch15 -N -e \
  "SHOW GLOBAL VARIABLES WHERE Variable_name IN ('innodb_use_native_aio','innodb_linux_aio','version')"
sudo docker rm -f ch15-maria >/dev/null
