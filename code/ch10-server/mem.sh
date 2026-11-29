#!/bin/sh
# Runs on the server VM: memory per connection. Start a server, note its
# resident memory and the kernel's TCP buffer memory, have the client open
# 5,000 idle connections (one PING each), and measure again.
# Usage: CLIENT=10.128.0.20 ./mem.sh NAME [N]
cd "$(dirname "$0")"
NAME=${1:?usage: mem.sh NAME [N]}; N=${2:-5000}
: "${CLIENT:?set CLIENT to the client VM internal IP}"
ME=$(hostname -I | awk '{print $1}')
SSH="ssh -i $HOME/.ssh/bench_ed25519 -o BatchMode=yes $CLIENT"
ulimit -n 65536
. ./servers.sh
set -- $(start_server $NAME) || exit 1
PORT=$1; PID=$2
look() { # RSS (KiB), threads, TCP sockets in use, TCP buffer memory
  # (pages), kernel slab plus thread stacks (KiB: socket structures and
  # each thread's 16 KiB kernel stack live there)
  echo "$(awk '/VmRSS/{print $2}' /proc/$PID/status) \
$(ls /proc/$PID/task | wc -l) \
$(awk '/^TCP:/{print $3, $NF}' /proc/net/sockstat) \
$(awk '/^(Slab|KernelStack):/{k += $2} END {print k}' /proc/meminfo)"
}
sleep 1; before=$(look)
$SSH "python3 holdconns.py $ME $PORT $N 12" > /tmp/hold.txt &
H=$!
for i in $(seq 1 100); do grep -q holding /tmp/hold.txt && break; sleep 0.2; done
sleep 2; during=$(look)
wait $H; stop_server $PID
h=$(cat /tmp/hold.txt)
echo "$before $during" | awk -v name=$NAME -v n=$N -v h="$h" '
  { printf "%-16s %s\n", name, h
    printf "%-16s rss %d -> %d KiB (%.1f KiB per connection), " \
      "threads %d -> %d, tcp sockets %d -> %d, tcp buffers %.2f KiB " \
      "and kernel %.1f KiB per connection\n",
      name, $1, $6, ($6 - $1) / n, $2, $7, $3, $8, ($9 - $4) * 4 / n,
      ($10 - $5) / n }'
