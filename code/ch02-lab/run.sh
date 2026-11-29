#!/bin/sh
# Chapter 2: everything the chapter shows, in order. Needs code/db/install.sh
# and code/kvring. About 10 minutes on an e2-standard-2.
cd "$(dirname "$0")"
echo "######## checks.sh";  ./checks.sh
echo "######## fdinfo.sh";  ./fdinfo.sh
echo "######## kvring smoke test"; ../kvring/smoke.sh
echo "######## kvbench.sh"; ./kvbench.sh 3
echo "######## pgbench.sh"; ./pgbench.sh 3
