#!/bin/sh
# Like on.sh, but holds a lock on the VM while the command runs, so two people
# (or two writers) never build or measure at the same time on a 2-CPU machine.
# Usage: ./locked.sh NAME 'command'
. "$(dirname "$0")/env.sh"
NAME=${1:?usage: locked.sh NAME command}; shift
# -o: the command does not inherit the lock's file descriptor, so a server it
# starts in the background (PostgreSQL, Redis) cannot keep the VM locked.
CMD="flock -o \$HOME/.vm.lock sh -c '. \$HOME/.cargo/env; $*'"
gcloud compute ssh "$NAME" --project="$PROJECT" --zone="$ZONE" \
  --quiet --verbosity=error --command="$CMD"
