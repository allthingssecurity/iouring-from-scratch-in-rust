#!/bin/sh
# Summarise pg.sh output: for each setting and client count, the min and
# max over the runs of transactions/s, p50 and p99 (ms), and transactions
# per WAL sync. Usage: pgsummary.sh FILE
printf "%-6s %4s %13s %11s %13s %13s\n" config c tx/s "p50 ms" "p99 ms" \
  tx/sync
awk '
function mm(name, v) { if (!((k, name) in lo) || v < lo[k, name]) lo[k, name] = v
                       if (!((k, name) in hi) || v > hi[k, name]) hi[k, name] = v }
/ c=[0-9]+ run / {
  k = $1 " " substr($2, 3)
  if (!(k in seen)) { seen[k] = 1; order[++m] = k }
  mm("t", $5 + 0); mm("p50", $8 + 0); mm("p99", $11 + 0)
  mm("b", ($(NF - 8) + 0) / ($(NF - 5) + 0))
}
END {
  for (i = 1; i <= m; i++) {
    k = order[i]; split(k, a, " ")
    printf "%-6s %4d %6.0f-%-6.0f %5.2f-%-5.2f %6.2f-%-6.2f %6.1f-%-6.1f\n",
      a[1], a[2], lo[k, "t"], hi[k, "t"], lo[k, "p50"], hi[k, "p50"],
      lo[k, "p99"], hi[k, "p99"], lo[k, "b"], hi[k, "b"]
  }
}' "${1:?usage: pgsummary.sh FILE}"
