#!/bin/sh
# usage: walk.sh <theme> — drive a fresh DBeaver through every reference screen (same coordinates as the Light run)
R=$(dirname "$(readlink -f "$0")"); T=$1; export DISPLAY=:99
shot() { xdotool mousemove 1900 1070; sleep 1; "$R/shot.sh" "$T-$1" >/dev/null && echo "captured $T-$1"; }
nwin() { xdotool search --onlyvisible --name "." | wc -l; }
"$R/wait-window.sh" "$T" >/dev/null || { echo "no window"; exit 1; }
shot 00-empty-workspace
# connect (driver download dialog on first connect)
xdotool mousemove 11 141 click 1
for i in $(seq 1 20); do [ "$(nwin)" -gt 1 ] && break; sleep 1; done
[ "$(nwin)" -gt 1 ] && { xdotool mousemove 1106 597 click 1; for i in $(seq 1 90); do [ "$(nwin)" -le 1 ] && break; sleep 1; done; }
# wait until the tree has loaded before expanding Tables (otherwise every later click lands a row off)
sleep 8; xdotool mousemove 28 166 click 1; sleep 3; xdotool mousemove 100 141 click 1
# SQL editor + results
xdotool key ctrl+bracketright; sleep 4; xdotool mousemove 1000 400 click 1; sleep 0.5
tl() { xdotool type --delay 25 -- "$1"; sleep 0.6; xdotool key Escape; sleep 0.2; }
tl "-- Top customers by revenue"; xdotool key Return
tl "SELECT o.customer_id, c.email, count(*) AS orders, round(sum(o.total), 2) AS revenue"; xdotool key Return
tl "FROM orders o JOIN customers c ON c.id = o.customer_id"; xdotool key Return
tl "WHERE o.status <> 'cancelled'"; xdotool key Return
tl "GROUP BY o.customer_id, c.email ORDER BY revenue DESC LIMIT 200;"; xdotool key Return; xdotool key Return
tl "SELECT * FROM orders o WHERE o.created_at >= '2026-11-01' ORDER BY o.id;"
sleep 1; xdotool key ctrl+Return; sleep 5
xdotool mousemove 1300 400; sleep 1; shot 01-sql-editor
# table editor, DDL, indexes, diagram
xdotool mousemove 100 266 click --repeat 2 --delay 80 1; sleep 5; shot 02-table-editor
xdotool mousemove 530 399 click 1; sleep 2; shot 03-table-ddl
xdotool mousemove 530 321 click 1; sleep 2; shot 04-table-indexes
xdotool mousemove 692 117 click 1; sleep 6; shot 05-er-diagram
# connection wizard
xdotool mousemove 240 600 click 1; xdotool key shift+ctrl+n; sleep 4
D=$(xdotool search --onlyvisible --name "Connect to a database" | head -1)
xdotool windowmove $D 510 140 windowsize $D 900 780; sleep 2; shot 06-connect-wizard-drivers
xdotool mousemove 1250 325 click 1; sleep 1; xdotool mousemove 1119 885 click 1; sleep 4; shot 07-connect-wizard-driver-variant
xdotool mousemove 1110 885 click 1; sleep 5; shot 08-connect-wizard-postgres-main
xdotool key Escape; sleep 2
# window menu, preferences
xdotool mousemove 435 13 click 1; sleep 2; shot 09-window-menu
xdotool mousemove 467 368 click 1; sleep 5
P=$(xdotool search --onlyvisible --name "Preferences" | head -1)
xdotool windowmove $P 410 120 windowsize $P 1100 820; sleep 2; shot 10-preferences
xdotool mousemove 427 300 click 1; sleep 2
xdotool mousemove 500 350 click 1; sleep 3; shot 11-preferences-appearance
xdotool mousemove 474 400 click 1; sleep 4; shot 12-preferences-keys
xdotool key Escape; sleep 2
# pending edit in the results grid
xdotool mousemove 600 81 click 1; sleep 2
xdotool mousemove 840 695 click 1; sleep 0.5; xdotool key Return; sleep 1; xdotool key ctrl+a; xdotool type --delay 20 "shipped"; xdotool key Return; sleep 1
xdotool mousemove 840 752 click 1; sleep 1; xdotool mousemove 1300 300; sleep 1; shot 13-grid-pending-edit
echo "walk done"
