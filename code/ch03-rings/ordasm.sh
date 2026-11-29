#!/bin/sh
# Print the machine code of ordasm's functions for x86-64 and AArch64.
# Only assembly is emitted, so no AArch64 linker is needed.
cd "$(dirname "$0")/ordasm" || exit 1
. ~/.cargo/env
rustup target add aarch64-unknown-linux-gnu >/dev/null 2>&1
for t in x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu; do
  echo "== $t"
  cargo rustc -q --release --lib --target $t -- --emit asm || exit 1
  s=$(ls -t $(find ../../target/$t -name 'ordasm-*.s') | head -1)
  # Keep the instructions of each function, drop assembler directives.
  awk '/^(tail_|spin_)[a-z_]*:/ {f=1; print; next}
       f && /^\.Lfunc_end/ {f=0}
       f && ($1 ~ /^\.LBB/ || $1 !~ /^\./) && $1 != "" {print}' "$s"
done
