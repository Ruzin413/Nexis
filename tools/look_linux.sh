#!/bin/bash
# Opens files with Nexis on a screen nobody sees and takes a picture of each.
#
#   xvfb-run -s "-screen 0 1280x800x24" tools/look_linux.sh <nexis> <folder for pictures> FILE...
#
# CLICK=x,y presses there before the picture is taken.
# Fails when Nexis ends by itself, shows no window or paints nothing.
# Needs xdotool and ImageMagick.
set -uo pipefail
nexis=$1; out=$2; shift 2
mkdir -p "$out"
bad=0
for file in "$@"; do
  name=$(basename "$file")
  data=$(mktemp -d)
  "$nexis" "--data-dir=$data" "$file" > "$out/$name.txt" 2>&1 &
  pid=$!
  window=
  for _ in $(seq 60); do
    kill -0 $pid 2>/dev/null || break
    window=$(xdotool search --onlyvisible --class nexis 2>/dev/null | head -1)
    [ -n "$window" ] && break
    sleep 1
  done
  # Time to open the file and to paint it without a graphics card.
  [ -n "$window" ] && sleep 10
  if [ -n "$window" ] && [ -n "${CLICK:-}" ]; then
    xdotool mousemove "${CLICK%,*}" "${CLICK#*,}" click 1
    sleep 3
  fi
  if ! kill -0 $pid 2>/dev/null; then
    wait $pid; echo "$name: Nexis ended by itself with $?"; bad=1
  elif [ -z "$window" ]; then
    echo "$name: no window after a minute"; bad=1
  else
    import -window root "$out/$name.png"
    colors=$(identify -format %k "$out/$name.png")
    echo "$name: window \"$(xdotool getwindowname "$window")\", $colors colors"
    [ "${colors:-0}" -gt 50 ] || { echo "$name: nothing is painted"; bad=1; }
  fi
  kill $pid 2>/dev/null
  wait $pid 2>/dev/null
  cat "$out/$name.txt" "$data"/logs/*.txt 2>/dev/null | head -60
  rm -rf "$data"
done
exit $bad
