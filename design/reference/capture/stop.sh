#!/bin/sh
# usage: stop.sh <theme>
pkill -f "[c]fg-$1"; for i in $(seq 1 20); do pgrep -f "[c]fg-$1" >/dev/null || exit 0; sleep 1; done; pkill -9 -f "[c]fg-$1"
