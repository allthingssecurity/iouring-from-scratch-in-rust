# io_uring from Scratch in Rust: the code

This is the code for the book **[io_uring from Scratch in Rust](https://leanpub.com/iouringfromscratchinrust)**:
fast, asynchronous I/O on Linux with the kernel's shared rings, for files and sockets. The book sets up a ring by
hand with nothing but the `libc` crate (`io_uring_setup`, three `mmap`s, the memory barriers, `io_uring_enter`), then
moves to the `io-uring` crate, a small key-value server called kvring, our own async runtime, and real databases.
Every chapter says what io_uring saves or costs, with a number we measured, and says so when it is not faster.

Every program here ran on real Google Cloud VMs. `results/raw/` holds the outputs the book quotes, and
`results/verify/` holds the reruns on fresh VMs, including the free e2-micro.

## What's where

| Folder | Chapter | What it covers |
|---|---|---|
| `code/lab/` | 2 | create, set up, use and delete the lab VMs with `gcloud` |
| `code/db/` | 2 | install PostgreSQL, MariaDB, Redis, Valkey and Dragonfly, all stopped until a chapter needs them |
| `code/kvring/` | 2 on | kvring's shared core (RESP parser and store) and the plain threaded version |
| `code/ch01-why/` | 1 | waiting for I/O: what a system call costs, and a first io_uring `cat` |
| `code/ch02-lab/` | 2 | the lab and the databases as the book finds them |
| `code/ch03-rings/` | 3 | the rings by hand |
| `code/ch04-queues/` | 4 | submissions and completions: out of order, overflow, short reads |
| `code/ch05-workers/` | 5 | where the work happens: inline, poll, io-wq |
| `code/ch06-fewer/` | 6 | fewer system calls: batching, registered files and buffers, SQPOLL |
| `code/ch07-chains/` | 7 | chains, timeouts and cancel |
| `code/ch08-languages/` | 8 | the same tool in C, tokio-uring, monoio, compio and others |
| `code/ch09-copy/` | 9 | reading fast, and the nightly backup |
| `code/ch10-server/` | 10 | a server for 5,000 clients |
| `code/ch11-runtime/` | 11 | our own async runtime |
| `code/ch12-commit/` | 12 | group commit |
| `code/ch13-beyond/` | 13 | beyond files and sockets |
| `code/ch14-observe/` | 14 | observing io_uring with strace, perf and bpftrace |
| `code/ch15-security/` | 15 | security: seccomp, AppArmor, containers, audit |
| `code/ch16-limits/` | 16 | when not to use it |
| `code/ch17-design/` | 17 | designing an io_uring system |
| `results/raw/` | all | the real outputs quoted in the book |
| `results/verify/` | all | reruns on fresh VMs and on the free e2-micro |

## Before you start

- **Your laptop (macOS or Linux):** a terminal, git, and Google's `gcloud` CLI (`brew install --cask gcloud-cli` on
  macOS, Google's apt repository on Ubuntu/Debian, or Cloud Shell, which has both). No Rust and no compiler: nothing
  is built on the laptop.
- **Google Cloud:** an account with billing, a project of your own (`gcloud config set project ...`), and the
  Compute Engine API switched on (`gcloud services enable compute.googleapis.com`). Set a budget alert.
- **The lab VM:** Rust (rustup), liburing, fio, strace, perf, bpftrace and cyclictest are installed on the VM by
  `code/lab/setup-vm.sh`; the databases by `code/db/install.sh`.

The book's "Before you start" section covers each step, and what to delete when you stop (including the extra
`pd-balanced` disk of chapters 9 and 12, which deleting the VM leaves behind). Chapter 2 builds the lab.

## Running the lab

You need a Google Cloud account and `gcloud` (Cloud Shell works). Set `PROJECT` to your project ID, or leave it
unset to use the project `gcloud` uses now. Chapter 2 walks through it; in short:

    export PROJECT=my-project-id
    cd code/lab
    ./free-vm.sh uring1 && ./wait.sh uring1 && ./setup-vm.sh uring1   # e2-micro, Rust, liburing, fio, perf, bpftrace
    ./push.sh uring1 db kvring ch02-lab
    ./locked.sh uring1 'sh ~/code/db/install.sh'
    ./down.sh uring1                                                  # delete it when you're done

The main VM fits Google's always-free tier. The benchmarks run on a short-lived `e2-standard-2`, and chapters 10
and 16 add a client VM; those are not free, so delete them when you stop.

## Notes

- In the outputs, the lab user's name and the Google Cloud project ID have been replaced (`user`, `my-project`).
  Everything else is as it came off the VMs.
- This is teaching code. It has not been audited; test it before you rely on it.
