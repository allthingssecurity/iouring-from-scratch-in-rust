#!/bin/sh
# Install the databases the book measures, all stopped and disabled: each
# chapter's run.sh starts only what it needs (the free VM has 1 GB).
#   PostgreSQL 18 (PGDG apt, linked with liburing), MariaDB 10.11 (InnoDB uses
#   io_uring), Redis 7.0 and Valkey 7.2 (epoll), Dragonfly v2.1 (io_uring).
set -e
APT="sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -qq"
$APT postgresql-common curl >/dev/null
# PostgreSQL 18 comes from the PostgreSQL project's own apt repository (PGDG).
L=/etc/apt/sources.list.d
[ -f $L/pgdg.list ] || [ -f $L/pgdg.sources ] ||
  sudo /usr/share/postgresql-common/pgdg/apt.postgresql.org.sh -y >/dev/null
$APT postgresql-18 mariadb-server redis-server redis-tools \
  valkey-server >/dev/null
for s in postgresql mariadb redis-server valkey-server; do
  sudo systemctl disable --now "$s" >/dev/null 2>&1 || true
done
# apt started Valkey on Redis's port 6379, where it failed: clear that.
sudo systemctl reset-failed valkey-server 2>/dev/null || true
# Valkey and Redis both default to port 6379; give Valkey 6380.
sudo sed -i 's/^port 6379/port 6380/' /etc/valkey/valkey.conf
# Dragonfly: one static binary from the release, checked against its hash.
DF_TAG=v2.1
DF_SHA=99c4abdfb0f08de9b228e6bea943ba549e7432ac58386279d6ae08b845f31ae5
if ! /usr/local/bin/dragonfly --version 2>/dev/null | grep -q "$DF_TAG"; then
  GH=https://github.com/dragonflydb/dragonfly/releases/download
  curl -sSfL -o /tmp/dragonfly.tgz "$GH/$DF_TAG/dragonfly-x86_64.tar.gz"
  echo "$DF_SHA  /tmp/dragonfly.tgz" | sha256sum -c --quiet
  tar -xzf /tmp/dragonfly.tgz -C /tmp
  sudo install -m 755 /tmp/dragonfly-x86_64 /usr/local/bin/dragonfly
fi
/usr/lib/postgresql/18/bin/postgres --version
mariadbd --version 2>/dev/null || /usr/sbin/mariadbd --version
redis-server --version | cut -d' ' -f1-3
valkey-server --version | cut -d' ' -f1-3
/usr/local/bin/dragonfly --version 2>&1 | head -1 | sed 's/\x1b\[[0-9;]*m//g'
ldd /usr/lib/postgresql/18/bin/postgres | grep -o 'liburing[^ ]*'
ldd /usr/sbin/mariadbd | grep -o 'liburing[^ ]*'
