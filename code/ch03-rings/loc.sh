#!/bin/sh
# Lines of Rust (not blank, not comments) in rawring and in the io-uring
# crate's source, file by file.
cd "$(dirname "$0")"
code() { awk '{ sub(/^[ \t]+/, "") } $0 != "" && $0 !~ /^\/\//' "$@" |
  wc -l; }
echo "rawring/src/lib.rs $(code rawring/src/lib.rs)"
echo "rawring/src/main.rs $(code rawring/src/main.rs)"
src=$(ls -d ~/.cargo/registry/src/*/io-uring-0.7.16/src | head -1)
cd "$src" || exit 1
for f in $(find . -name '*.rs' | sort); do
  echo "io-uring $f $(code $f)"
done
echo "io-uring total $(code $(find . -name '*.rs'))"
echo "io-uring without sys/ $(code $(find . -name '*.rs' -not -path './sys/*'))"
