# The lab's locked.sh runs our scripts under flock(1), which leaves the lock
# file open in this shell. A server started from here (PostgreSQL,
# Dragonfly) would inherit it and hold the VM's lock after we exit, so we
# close it first. (flock -o would do this for every command.)
for fd in /proc/$$/fd/*; do
  case $(readlink "$fd") in
    */.vm.lock) eval "exec ${fd##*/}>&-" ;;
  esac
done
