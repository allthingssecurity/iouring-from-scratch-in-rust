#!/bin/sh
# The same file read and TCP connect, done with system calls and through
# io_uring, under four kinds of watcher: strace, a seccomp filter, an io_uring
# tracepoint and an LSM hook (bpftrace on security_file_open and
# security_socket_connect). The peer is the VM's own sshd on port 22.
cd "$(dirname "$0")"
./build.sh >/dev/null || exit 1
echo "# $(hostname -s), $(nproc) vCPUs, kernel $(uname -r), $(date -u +%F)"
F=../target/release/ringfetch
S=/tmp/ch15-secret.txt
echo "kvring admin token: 7f3a-not-a-real-token" > $S
echo "== 1. strace -f -e trace=openat,read,connect, plain system calls"
strace -f -e trace=openat,read,connect $F --plain $S 22 2>&1 |
  grep -v -E "ld.so.cache|/lib/x86_64|^read\(3, \"\\\\177ELF"
echo "== 2. the same, through io_uring"
strace -f -e trace=openat,read,connect $F $S 22 2>&1 |
  grep -v -E "ld.so.cache|/lib/x86_64|^read\(3, \"\\\\177ELF"
echo "== 3. strace -c of the io_uring run: every syscall it made"
strace -f -c -o /tmp/ch15-sc $F $S 22 >/dev/null; head -14 /tmp/ch15-sc
echo "== 4. seccomp filter that denies open and openat"
$F --deny-open --plain $S 22
$F --deny-open $S 22
echo "== 5. io_uring tracepoint and LSM hooks (bpftrace)"
sudo bpftrace -q -e '
tracepoint:io_uring:io_uring_submit_req /pid == cpid/ {
  printf("submit_req   %-16s %s\n", comm, str(args.op_str)); }
kprobe:security_file_open /pid == cpid/ {
  $f = (struct file *)arg0;
  printf("file_open    %-16s %s\n", comm, str($f->f_path.dentry->d_name.name));
}
kprobe:security_socket_connect /pid == cpid/ {
  $sa = (struct sockaddr_in *)arg1;
  printf("socket_connect %-14s port %d\n", comm, bswap($sa->sin_port)); }' \
  -c "$F $S 22" 2>&1 | grep -v -E "ld.so.cache|libc.so|libgcc"
