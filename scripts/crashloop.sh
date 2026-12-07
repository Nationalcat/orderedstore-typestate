#!/usr/bin/env bash
# 開機自動執行：檢查上一輪 → 啟動所有寫法 → 隨機延遲 → sysrq-c 讓核心 panic（模擬斷電）。
# 由 osx-crashloop.service 呼叫。停止迴圈：建立 /boot/firmware/STOP_CRASHLOOP 或 /var/lib/osx/STOP
set -u
STATE=/var/lib/osx
DATA=${DATA:-/var/lib/osx/data}
ACK=$STATE/ack
OSX=/usr/local/bin/osx
MAX=${MAX_CYCLES:-300}
MAXDELAY_MS=${MAXDELAY_MS:-8000}
TAG=${TAG:-default}
mkdir -p "$STATE"
cycle=$(cat "$STATE/cycle" 2>/dev/null || echo 0)

if [ "$cycle" -gt 0 ]; then
  [ -s "$STATE/results.csv" ] || echo "tag,cycle,variant,kind,status,acked,observed,lost_acked,bad_records,detail,delay_ms" > "$STATE/results.csv"
  delay=$(cat "$STATE/last_delay" 2>/dev/null || echo NA)
  "$OSX" check "$DATA" "$ACK" --cycle "$cycle" | tail -n +2 | sed "s|^|$TAG,|; s|\$|,$delay|" >> "$STATE/results.csv"
  sync
fi

if [ -e /boot/firmware/STOP_CRASHLOOP ] || [ -e "$STATE/STOP" ] || [ "$cycle" -ge "$MAX" ]; then
  echo "crashloop stopped at cycle $cycle" | systemd-cat -t osx-crashloop
  exit 0
fi

# 開機後等系統穩定，也給使用者機會 ssh 進來建立 STOP 檔
sleep 15
[ -e "$STATE/STOP" ] && exit 0

"$OSX" setup "$DATA" "$ACK"
cycle=$((cycle+1))
delay=$(( (RANDOM * 32768 + RANDOM) % MAXDELAY_MS ))
echo "$cycle" > "$STATE/cycle.tmp" && sync "$STATE/cycle.tmp" && mv "$STATE/cycle.tmp" "$STATE/cycle"
echo "$delay" > "$STATE/last_delay"
sync

"$OSX" run "$DATA" "$ACK" --interval-ms 20 > "$STATE/run.out" 2>&1 &
for _ in $(seq 50); do grep -q READY "$STATE/run.out" 2>/dev/null && break; sleep 0.1; done
sleep "$(awk -v d=$delay 'BEGIN{printf "%.3f", d/1000}')"
echo c > /proc/sysrq-trigger
