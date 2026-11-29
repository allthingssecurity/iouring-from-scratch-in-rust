#!/bin/sh
# Three file systems to compare: ext4 (the boot disk, /var/tmp), tmpfs
# (/dev/shm) and XFS on a 1 GiB loop file. Idempotent.
set -e
M=/mnt/ch05xfs
if ! mountpoint -q $M; then
  sudo mkdir -p $M
  [ -f /var/tmp/ch05-xfs.img ] || {
    sudo truncate -s 1G /var/tmp/ch05-xfs.img
    sudo mkfs.xfs -q /var/tmp/ch05-xfs.img
  }
  sudo mount -o loop /var/tmp/ch05-xfs.img $M
  sudo chown "$(id -u):$(id -g)" $M
fi
df -T /var/tmp /dev/shm $M | awk '{print $1, $2, $7}'
