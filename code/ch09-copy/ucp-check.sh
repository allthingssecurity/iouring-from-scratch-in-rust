#!/bin/sh
# Does ucp copy correctly in every mode? Odd sizes test the O_DIRECT tail,
# a directory tests the tree walk. Every copy is compared with cmp.
cd "$(dirname "$0")"
UCP=../target/release/ucp
D=$HOME/ch09data/check; rm -rf "$D"; mkdir -p "$D/src/sub"
for n in 0 1 4095 4096 4097 1048699 10485760 33554431; do
  head -c $n /dev/urandom > "$D/src/f$n"
done
cp "$D/src/f4097" "$D/src/sub/inner"; ln -s f1 "$D/src/link"
fail=0
for m in "" "-q 1" "-q 32 -b 64" "--direct" "--direct --fixed" "--fixed" \
         "--nolink" "--nolink --direct --fixed" "--splice" "--rate 20"; do
  rm -rf "$D/dst"
  out=$($UCP $m "$D/src" "$D/dst" 2>&1) || { echo "FAIL [$m]: $out"; fail=1; }
  if diff -r --no-dereference "$D/src" "$D/dst" >/dev/null; then
    echo "ok   [$m] $out"
  else
    echo "DIFF [$m]"; fail=1
  fi
done
rm -rf "$D"
exit $fail
