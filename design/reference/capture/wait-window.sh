#!/bin/sh
# usage: wait-window.sh <theme> — wait for the main window, size it to 1920x1080, print its id
export DISPLAY=:99
for i in $(seq 1 120); do
  w=$(xdotool search --onlyvisible --name "DBeaver 26" 2>/dev/null | head -1)
  [ -n "$w" ] && { sleep 3; xdotool windowmove $w 0 0 windowsize $w 1920 1080; sleep 3; xdotool mousemove 1900 1070; echo "$w"; exit 0; }
  pgrep -f "[c]fg-$1" >/dev/null || { echo "exited"; exit 1; }
  sleep 1
done; echo timeout; exit 1
