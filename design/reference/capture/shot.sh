#!/bin/sh
# usage: shot.sh <name>  — screenshot the whole Xvfb screen
R=$(dirname "$(readlink -f "$0")")
DISPLAY=:99 import -window root "$R/shots/$1.png" && echo "$R/shots/$1.png"
