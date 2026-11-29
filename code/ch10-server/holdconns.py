#!/usr/bin/env python3
"""Runs on the client VM: open N connections to a server, send one PING on
each and wait for its PONG (so the server has really taken every client),
then hold them all open and idle for SECS seconds.
Usage: holdconns.py HOST PORT N SECS"""
import resource, socket, sys, time

host, port, n, secs = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), float(sys.argv[4])
resource.setrlimit(resource.RLIMIT_NOFILE, (n + 100, n + 100))
socks = []
for i in range(n):
    s = socket.create_connection((host, port))
    s.sendall(b"PING\r\n")
    socks.append(s)
ok = sum(1 for s in socks if s.recv(16).startswith(b"+PONG"))
print(f"{ok} of {n} connections answered PONG; holding {secs:.0f} s", flush=True)
time.sleep(secs)
