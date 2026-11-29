# Sort the lines of `perf report --stdio --no-children --sort dso,sym` into
# a few buckets, by the function the CPU was in (its own time only, not its
# callees). Idle is reported apart; the shares are of the busy samples.
# Input lines look like:  12.34%  [kernel.kallsyms]  [k] tcp_sendmsg_locked
function bucket(dso, k, s) {
  if (s ~ /^(intel_idle|cpuidle|default_idle|poll_idle|do_idle|acpi_idle|pv_native_safe_halt|native_safe_halt|cpu_startup_entry|mwait_idle)/)
    return "idle"
  if (!k) {
    # libc's wrappers: samples land on the instruction after `syscall`
    if (s ~ /^(syscall|__send|send|recv|__recv|epoll_wait|read|write|__libc_write|__libc_read|sendto|recvfrom|__GI___libc_write|__GI___libc_read)$/)
      return "system call crossing"
    if (s ~ /^(malloc|free|cfree|realloc|_int_|__libc_malloc|__libc_free|__libc_realloc|tcache|__rust_alloc|__rust_dealloc|__rust_realloc|alloc::)/)
      return "user: malloc/free"
    if (s ~ /^(__memmove|__memcpy|memcpy|memmove|__memset|memset)/)
      return "user: server code"
    return "user: server code"
  }
  if (s ~ /(entry_SYSCALL|syscall_return|do_syscall|syscall_exit|exit_to_user|x64_sys_call|clear_bhb|entry_SYSRET|syscall_enter|__x64_sys_)/)
    return "system call crossing"
  if (s ~ /^(fget|__fget|fdget|__fdget|fput|__fput|fd_install)/)
    return "kernel: file lookup"
  if (s ~ /(_thunk|^srso_|^retbleed_|^entry_untrain_ret|^write_ibpb|^entry_ibpb)/)
    return "kernel: Spectre thunks"
  if (s ~ /^(aa_|apparmor_|security_|__security|bpf_lsm)/) return "kernel: LSM (AppArmor)"
  if (s ~ /^(io_|__io_|io_uring|tctx_task_work)/) return "kernel: io_uring"
  if (s ~ /^(ep_|do_epoll|__ep_|epoll)/) return "kernel: epoll"
  if (s ~ /^(rep_movs|copy_user|_copy_to_iter|_copy_from_iter|copy_page|__copy|memcpy|memmove|memset|skb_copy_datagram)/)
    return "kernel: copy to/from user"
  if (s ~ /^(kmem_cache|__kmalloc|kmalloc|kfree|__kfree|__slab|___slab|slab_|__alloc_pages|alloc_pages|page_frag|__page_frag|mod_memcg|__mod_memcg|memcg|kernel_init_pages|clear_page|obj_cgroup|refill_obj|__memcg|drain_obj|get_page_from_freelist|__rmqueue|free_unref)/)
    return "kernel: memory alloc"
  if (s ~ /^(tcp|__tcp|ip_|__ip|ipv4|inet|__inet|sock_|__sock|sk_|__sk|skb|__skb|kfree_skb|consume_skb|napi|__napi|net_|__net|netif|__netif|dev_|__dev|loopback|process_backlog|nf_|validate_xmit|eth_|lock_sock|release_sock|__release_sock|bpf_skops|raw_v4|udp|__local_bh|do_softirq|__do_softirq|handle_softirqs|irq_exit|neigh|dst_|__dst|rt_|fib|lookup_|mptcp|security_sock|apparmor_socket|recv|send|__sys_)/)
    return "kernel: TCP/IP stack"
  if (s ~ /^(schedule|__schedule|try_to_wake|ttwu|enqueue|dequeue|pick_|update_|finish_task|__wake_up|wake_up|select_task|psi_|set_next|put_prev|sched_|__switch_to|switch_mm|context_switch|reweight|avg_vruntime|place_entity|check_preempt|resched|__resched|native_sched|prepare_task|raw_spin|_raw_spin|__raw_spin|queued_spin|native_queued|hrtimer|__hrtimer|ktime|tick_|__update|read_tsc|cpuacct|account_|irqtime|vtime|rcu_|__rcu|task_work|__task_work|autoremove_wake|default_wake)/)
    return "kernel: scheduler, locks, timers"
  return "kernel: other"
}
/%/ && NF >= 4 {
  pct = $1; sub(/%/, "", pct)
  k = ($3 == "[k]")
  s = $4
  b = bucket($2, k, s)
  share[b] += pct
  if (b != "idle") busy += pct
  if (b == "kernel: other") {
    if (!(s in other)) order[++m] = s
    other[s] += pct
  }
  if (!k && b != "idle") {
    if (!(s in user)) uorder[++u] = s
    user[s] += pct
  }
}
END {
  printf "  busy %.1f%%, idle %.1f%% of CPU 1's samples\n", busy, share["idle"]
  nb = split("user: server code|user: malloc/free|system call crossing|" \
    "kernel: io_uring|kernel: epoll|kernel: TCP/IP stack|" \
    "kernel: copy to/from user|kernel: memory alloc|kernel: file lookup|" \
    "kernel: LSM (AppArmor)|kernel: Spectre thunks|" \
    "kernel: scheduler, locks, timers|kernel: other", names, "|")
  for (i = 1; i <= nb; i++)
    if (busy > 0)
      printf "  %-34s %5.1f%% of busy\n", names[i], 100 * share[names[i]] / busy
  if (VERBOSE) {
    print "  largest kernel functions in \"other\":"
    for (i = 1; i <= m && i <= 400; i++) if (other[order[i]] >= 0.3)
      printf "    %5.2f%%  %s\n", other[order[i]], order[i]
    print "  largest user-space functions (% of all samples):"
    for (i = 1; i <= u && i <= 400; i++) if (user[uorder[i]] >= 0.3)
      printf "    %5.2f%%  %s\n", user[uorder[i]], substr(uorder[i], 1, 60)
  }
}
