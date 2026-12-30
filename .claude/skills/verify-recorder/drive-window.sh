#!/usr/bin/env bash
# drive-window.sh <evidence folder>: go through every form of the window, then read the files back.
set -euo pipefail
out=${1:?usage: drive-window.sh <evidence folder>}
mkdir -p "$out/home" "$out/fonts"
out=$(realpath "$out")
cd "$(dirname "$0")/../../.."
export DISPLAY=:${VERIFY_DISPLAY:-87}
exe=$(cargo build --package recorder-app --package recorder-cli --message-format=json |
  jq -r 'select(.executable != null and .target.kind == ["bin"]) | .executable' |
  grep -vE "recorder-cli|transcribe")

# The app looks for the fonts of Windows. These stand in for them.
stand_in() { ln -sf "$(fc-match -f '%{file}' "$2")" "$out/fonts/$1"; }
stand_in YuGothM.ttc 'Noto Sans CJK JP'
stand_in YuGothB.ttc 'Noto Sans CJK JP:bold'
stand_in yumindb.ttf 'Noto Serif CJK JP:bold'

Xvfb "$DISPLAY" -screen 0 900x640x24 &
screen=$!
app=
trap 'kill ${app:+"$app"} "$screen"' EXIT
sleep 1
HOME=$out/home RECORDER_FONTS=$out/fonts "$exe" --demo &
app=$!
window=$(timeout -k 1 20 xdotool search --sync --onlyvisible --name '.' | head -n 1)
test -n "$window"
xdotool windowmove "$window" 300 60
sleep 2

shot() { import -window root "$out/$1.png"; }
# Pixels in from the right and from the top, or from the bottom when negative.
click() {
  eval "$(xdotool getwindowgeometry --shell "$window")"
  local y=$2
  ((y < 0)) && y=$((HEIGHT + y))
  xdotool mousemove $((X + WIDTH - $1)) $((Y + y)) click 1
  sleep 1
}
takes() { find "$out/home" \( -name '*.wav' -o -name '*.flac' \) | wc -l; }

shot 01-before
click 40 62
shot 02-list-of-microphones
click 200 125
test "$(takes)" -eq 0
click 66 16
click 40 192
shot 03-formats
click 200 255
click 300 217
click 104 288
shot 04-press-keys
xdotool windowfocus "$window" key ctrl+alt+z
sleep 1
shot 05-settings
click 170 -36
click 170 218
sleep 2
shot 06-recording
click 18 22
shot 07-recording-in-window
click 18 16
shot 08-stop-and-quit
click 170 -34
click 66 16
shot 09-recording-again
click 60 22
sleep 1
shot 10-list
test "$(takes)" -eq 3
click 314 311
shot 11-playing
click 30 311
shot 12-menu
xdotool key Escape
click 85 311
shot 13-model
click 170 -30
click 30 311
click 100 247
xdotool windowfocus "$window" key ctrl+a
xdotool type meeting
xdotool key Return
sleep 1
shot 14-renamed
test "$(find "$out/home" -name 'm*.flac' -path '*/meeting/*' | wc -l)" -eq 2
click 66 16
shot 15-settings-again
xdotool windowfocus "$window" key Escape
sleep 1
shot 16-after-esc
click 18 16
shot 17-first-close
kill -0 "$app"
click 170 -97
sleep 1
! kill -0 "$app" 2>/dev/null
app=
./target/debug/recorder-cli check "$out"/home/*/*/ | tee "$out/check.txt"
