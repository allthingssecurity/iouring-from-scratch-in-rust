#!/bin/sh
# Lines of code (not blank, not comments), crates compiled, binary size as
# built and stripped, and shared libraries each version needs.
cd "$(dirname "$0")"
. ~/.cargo/env
T=../target/release
loc() { grep -v -E '^\s*(//|/\*|\*|$)' "$@" | wc -l; }
printf "%-11s %5s %7s %9s %9s  %s\n" program lines crates built stripped \
  "shared libraries"
for p in qcp-sync qcp-uring qcp-rustix qcp-c qcp-tokio qcp-monoio qcp-compio
do
  if [ $p = qcp-c ]; then
    l=$(loc c/qcp-c.c); n=-
  else
    l=$(loc $p/src/main.rs)
    n=$(cd $p && cargo tree -q --offline -e normal --prefix none |
        sed 's/ (\*)//' | sort -u | wc -l)
    n=$((n - 1)) # not counting the program itself
  fi
  strip -o /tmp/$p.stripped $T/$p
  libs=$(ldd $T/$p | awk '{print $1}' | grep -v -E "vdso|ld-linux" |
         tr '\n' ' ')
  printf "%-11s %5d %7s %9d %9d  %s\n" $p $l $n $(stat -c %s $T/$p) \
    $(stat -c %s /tmp/$p.stripped) "$libs"
  rm -f /tmp/$p.stripped
done
