#!/bin/sh
# kernel.io_uring_disabled (0, 1, 2) and kernel.io_uring_group, seen by
# ringprobe as an ordinary user, as a member of the group, and as root.
# Puts both sysctls back to 0 and -1 when it ends, whatever happens.
cd "$(dirname "$0")"
./build.sh >/dev/null || exit 1
echo "# $(hostname -s), $(nproc) vCPUs, kernel $(uname -r), $(date -u +%F)"
restore() { sudo sysctl -q kernel.io_uring_disabled=0 kernel.io_uring_group=-1; }
trap restore EXIT
trap "exit 1" INT TERM
# A user with no sudo and no groups; the binary where it can run it.
id ringuser >/dev/null 2>&1 || sudo useradd -M -s /usr/sbin/nologin ringuser
getent group iouring >/dev/null || sudo groupadd iouring
sudo gpasswd -d ringuser iouring >/dev/null 2>&1
sudo install -D -m 755 ../target/release/ringprobe /tmp/ch15/ringprobe
P=/tmp/ch15/ringprobe
GID=$(getent group iouring | cut -d: -f3)
for v in 0 1 2; do
  sudo sysctl -q kernel.io_uring_disabled=$v
  echo "== kernel.io_uring_disabled = $v, io_uring_group = -1"
  printf "ringuser: "; sudo -u ringuser $P
  printf "root:     "; sudo $P
done
echo "== kernel.io_uring_disabled = 1, io_uring_group = $GID (iouring)"
sudo sysctl -q kernel.io_uring_disabled=1 kernel.io_uring_group=$GID
printf "ringuser, not a member: "; sudo -u ringuser $P
sudo gpasswd -a ringuser iouring >/dev/null
echo "groups of ringuser: $(id -Gn ringuser)"
printf "ringuser, member:       "; sudo -u ringuser $P
sudo gpasswd -d ringuser iouring >/dev/null
echo "== kernel.io_uring_disabled = 2, io_uring_group = $GID"
sudo sysctl -q kernel.io_uring_disabled=2
sudo gpasswd -a ringuser iouring >/dev/null
echo "groups of ringuser: $(id -Gn ringuser)"
printf "ringuser, member:       "; sudo -u ringuser $P
sudo gpasswd -d ringuser iouring >/dev/null
echo "== a ring made at 0 survives a switch to 2"
sudo sysctl -q kernel.io_uring_disabled=0 kernel.io_uring_group=-1
sudo -u ringuser $P hold 3 &
sleep 1
sudo sysctl -q kernel.io_uring_disabled=2
echo "(sysctl set to 2)"
printf "new ring: "; sudo -u ringuser $P
wait
restore
sysctl kernel.io_uring_disabled kernel.io_uring_group
