#!/bin/bash
# detach.sh LOG cmd... : run a command fully detached (survives the agent session)
log=$1; shift
setsid nohup "$@" > "$log" 2>&1 < /dev/null &
echo "pid $!"
