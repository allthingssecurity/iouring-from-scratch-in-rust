#!/bin/sh
# The small bpftrace scripts in bt/: rings being made when PostgreSQL starts,
# and which opcodes go where during a ucp copy and a cold PostgreSQL scan.
cd "$(dirname "$0")"
T=../target/release
cd ../ch09-copy && . ./pg-env.sh && cd ../ch14-observe
pg_start
$PSQL -c "alter system reset all" -c "alter system set io_method = io_uring"
pg_stop
echo "== bt/rings.bt while PostgreSQL starts with io_method=io_uring"
sudo bpftrace -q bt/rings.bt > /tmp/ch14-rings.txt 2>&1 &
sleep 3
pg_start; sleep 1; sudo pkill -INT -f 'bpftrace -q bt/rings.bt'; sleep 1
echo "$(grep -c pid /tmp/ch14-rings.txt) rings created; the first three:"
head -3 /tmp/ch14-rings.txt
echo "== bt/ops.bt and bt/lat.bt during ucp copying 256 MiB, cold"
head -c 268435456 /dev/urandom > $W/ch14.dat; sync
echo 3 | sudo tee /proc/sys/vm/drop_caches >/dev/null
printf '#!/bin/sh\nexec %s/ucp -q 8 %s/ch14.dat %s/ch14.copy\n' \
  "$(realpath $T)" $W $W > /tmp/ch14-run.sh; chmod +x /tmp/ch14-run.sh
sudo bpftrace -q bt/ops.bt -c "/bin/sh /tmp/ch14-run.sh" | grep -v '^ucp:'
echo 3 | sudo tee /proc/sys/vm/drop_caches >/dev/null
sudo bpftrace -q bt/lat.bt -c "/bin/sh /tmp/ch14-run.sh" | grep -v '^ucp:'
rm -f $W/ch14.dat $W/ch14.copy /tmp/ch14-run.sh
echo "== bt/ops.bt during 10 s of a cold count(*), io_method=io_uring"
cold
$PSQL -tAc "select count(*) from big" > /dev/null &
sudo timeout -s INT 10 bpftrace -q bt/ops.bt
wait
$PSQL -c "alter system reset all"; pg_stop
