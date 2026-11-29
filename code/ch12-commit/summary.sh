#!/bin/sh
# Summarise bench.sh output: for each config and client count, the min and
# max over the runs of SETs/s, p50 and p99 (ms), and records per commit.
# Usage: summary.sh FILE
printf "%-18s %4s %13s %11s %13s %9s\n" config c SET/s "p50 ms" "p99 ms" \
  /commit
awk '
function mm(name, v) { if (!((k, name) in lo) || v < lo[k, name]) lo[k, name] = v
                       if (!((k, name) in hi) || v > hi[k, name]) hi[k, name] = v }
/ c=[0-9]+ +run / {
  k = $1 " " substr($2, 3)
  if (!(k in seen)) { seen[k] = 1; order[++m] = k }
  mm("r", $5 + 0); mm("p50", $8 + 0); mm("p99", $11 + 0)
  if ($0 ~ /per commit/) mm("b", $(NF - 5) + 0)
}
END {
  for (i = 1; i <= m; i++) {
    k = order[i]; split(k, a, " ")
    b = ((k, "b") in lo) ? sprintf("%.1f-%.1f", lo[k, "b"], hi[k, "b"]) : "-"
    printf "%-18s %4d %6.0f-%-6.0f %5.2f-%-5.2f %6.2f-%-6.2f %9s\n", a[1],
      a[2], lo[k, "r"], hi[k, "r"], lo[k, "p50"], hi[k, "p50"],
      lo[k, "p99"], hi[k, "p99"], b
  }
}' "${1:?usage: summary.sh FILE}" | sort -s -k1,1
