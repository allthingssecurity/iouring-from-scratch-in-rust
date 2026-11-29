#!/bin/sh
# Create the client VM that chapters 10, 11 and 16 drive load from, on the
# same default network as the server (Google's default-allow-internal rule
# lets VMs talk on any port over 10.128.0.0/9), install the load tools, and
# copy the two scripts the server runs there over SSH (bench-client.sh for
# redis-benchmark, holdconns.py for the idle connections of mem.sh).
# Usage: ./client-vm.sh [NAME] [MACHINE]   (default uclient e2-standard-2)
# Delete it afterwards: ./down.sh uclient   (about 7 cents an hour)
set -e
cd "$(dirname "$0")"
NAME=${1:-uclient}
./free-vm.sh "$NAME" "${2:-e2-standard-2}"
./wait.sh "$NAME"
./setup-vm.sh "$NAME"
./copy-to.sh "$NAME" client-tools.sh ../ch10-server/bench-client.sh \
  ../ch10-server/holdconns.py
./on.sh "$NAME" 'sh client-tools.sh'
