#!/bin/bash
# Opens HarfFlip as a new user would, then allows Accessibility. Only for GitHub's throwaway Macs:
# it edits the system's permission database.
set -uo pipefail
app=/Applications/HarfFlip.app
failed=0
mkdir -p shots
ui() { osascript -e "tell application \"System Events\" to tell process \"harfflip\" to $1" 2>&1; }
icon() { ui 'get title of menu bar item 1 of menu bar 1'; }
expect() { # name, command, text, whether it must (1) or must not (0) contain it
  for _ in $(seq 20); do
    got=$($2)
    case "$got" in *"$3"*) hit=1 ;; *) hit=0 ;; esac
    [ "$hit" = "$4" ] && break
    sleep 1
  done
  if [ "$hit" = "$4" ]; then echo "ok   $1: $got"; else echo "FAIL $1: $got"; failed=1; fi
}
message() { ui 'get value of every static text of every window'; }

open $app
sleep 12
expect "icon warns without permission" icon "⚠️" 1
screencapture -x shots/1-not-allowed.png

# What System Settings stores when the switch is turned on.
codesign -d -r- $app 2>/dev/null | sed -n 's/^.*designated => //p' > req.txt
csreq -r req.txt -b req.bin
sudo sqlite3 "/Library/Application Support/com.apple.TCC/TCC.db" "INSERT OR REPLACE INTO access (service, client, client_type, auth_value, auth_reason, auth_version, csreq, flags) VALUES ('kTCCServiceAccessibility', 'io.github.yaseenhamied.harfflip', 0, 2, 4, 1, X'$(xxd -p req.bin | tr -d '\n')', 0)"
expect "warning goes away" icon "⚠️" 0
expect "icon is still there" icon "ع⇄A" 1
expect "says it is ready" message "HarfFlip is ready" 1
screencapture -x shots/2-allowed.png
[ "$(pgrep -x harfflip | wc -l)" -eq 1 ] && echo "ok   exactly one icon is running" || { echo "FAIL exactly one icon is running"; failed=1; }
exit $failed
