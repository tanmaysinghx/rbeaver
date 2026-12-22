#!/bin/sh
# usage: launch.sh <light|dark>  — fresh isolated DBeaver on Xvfb :99
R=$(dirname "$(readlink -f "$0")")
THEME=$1; WS=$R/ws-$THEME
rm -rf "$WS" "$R/cfg-$THEME" "$R/home-$THEME"; mkdir -p "$WS/General/.dbeaver" "$WS/.metadata/.plugins/org.eclipse.core.runtime/.settings" "$R/home-$THEME"
case $THEME in dark) ID=org.eclipse.e4.ui.css.theme.e4_dark;; *) ID=org.eclipse.e4.ui.css.theme.e4_default;; esac
printf 'eclipse.preferences.version=1\nthemeid=%s\n' "$ID" > "$WS/.metadata/.plugins/org.eclipse.core.runtime/.settings/org.eclipse.e4.ui.css.swt.theme.prefs"
cat > "$WS/General/.dbeaver/data-sources.json" <<JSON
{"folders": {}, "connections": {"sqlite_jdbc-demo": {"provider": "sqlite", "driver": "sqlite_jdbc", "name": "demo-shop.sqlite",
 "save-password": true, "configuration": {"database": "$R/demo-shop.sqlite", "url": "jdbc:sqlite:$R/demo-shop.sqlite",
 "configurationType": "MANUAL", "type": "dev", "auth-model": "native"}}}}
JSON
# Java ignores $HOME (it reads the passwd entry) and DBeaver also honours XDG_DATA_HOME: set both,
# or DBeaver writes into the real ~/.local/share/DBeaverData.
exec env -i PATH=/usr/bin:/bin HOME="$R/home-$THEME" XDG_DATA_HOME="$R/home-$THEME/.local/share" \
  XDG_CONFIG_HOME="$R/home-$THEME/.config" JAVA_TOOL_OPTIONS="-Duser.home=$R/home-$THEME" DISPLAY=:99 LANG=en_US.UTF-8 GTK_OVERLAY_SCROLLING=0 \
  dbus-run-session -- /usr/lib/dbeaver/dbeaver -nosplash -data "$WS" -configuration "$R/cfg-$THEME" > "$R/dbeaver-$THEME.log" 2>&1
