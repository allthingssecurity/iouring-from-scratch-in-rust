#!/bin/sh
# Summarise oneses.sh output: per server and shape, the number of runs and
# min to max (and mean) of GET rate, GET p99, server CPU per request,
# client busy, and the worst cyclictest pause.
# Usage: ./oneses-summary.sh oneses-epoll.txt oneses-uring.txt oneses-rt.txt
for f in "$@"; do
  awk -v f="$f" '
  function upd(k, v) { v += 0; if (!(k in mn) || v < mn[k]) mn[k] = v
    if (!(k in mx) || v > mx[k]) mx[k] = v; sm[k] += v; n[k]++ }
  / GET rps=/ { split($0, a, /[ =]/); s = $1 " " $2
    for (i = 1; i in a; i++) { if (a[i] == "rps") r = a[i+1]
      if (a[i] == "p99") q = a[i+1] }
    upd(s " get_krps", r / 1000); upd(s " get_p99_ms", q); shapes[s] = 1 }
  /server_cpu_us_per_req=/ { s = $1 " " $2
    match($0, /server_cpu_us_per_req=[0-9.]+/)
    upd(s " cpu_us", substr($0, RSTART + 22, RLENGTH - 22))
    match($0, /cyclictest_max_us=[0-9]+/)
    upd(s " ct_us", substr($0, RSTART + 18, RLENGTH - 18))
    match($0, /client_cpu_busy [0-9]+/)
    upd(s " client_pct", substr($0, RSTART + 16, RLENGTH - 16)) }
  END { for (s in shapes) for (m = 1; m <= 5; m++) {
      split("get_krps get_p99_ms cpu_us client_pct ct_us", ms, " ")
      k = s " " ms[m]
      printf "%s %s %-10s n=%d min=%.3f max=%.3f mean=%.3f\n", f, s, ms[m],
        n[k], mn[k], mx[k], sm[k] / n[k] } }' "$f"
done | sort -k1,1 -k2,2V -k3,3V
