#!/bin/sh
# Let the server VM run commands on the client VM over the internal network,
# so one script on the server can start a server, then drive the load from
# the client while it records the server's side.
# Usage: ./client-trust.sh SERVER CLIENT   (e.g. uring4 uclient)
cd "$(dirname "$0")"; . ./env.sh
SERVER=${1:?usage: client-trust.sh SERVER CLIENT}; CLIENT=${2:?}
./on.sh "$SERVER" '[ -f ~/.ssh/bench_ed25519 ] ||
  ssh-keygen -q -t ed25519 -N "" -f ~/.ssh/bench_ed25519'
KEY=$(./on.sh "$SERVER" 'cat ~/.ssh/bench_ed25519.pub')
./on.sh "$CLIENT" "grep -qF '$KEY' ~/.ssh/authorized_keys 2>/dev/null ||
  echo '$KEY' >> ~/.ssh/authorized_keys"
IP=$(gcloud compute instances describe "$CLIENT" --project="$PROJECT" \
  --zone="$ZONE" --format='value(networkInterfaces[0].networkIP)')
./on.sh "$SERVER" "ssh -i ~/.ssh/bench_ed25519 \
  -o StrictHostKeyChecking=accept-new $IP 'hostname; redis-benchmark --version'"
echo "client $CLIENT is at $IP"
