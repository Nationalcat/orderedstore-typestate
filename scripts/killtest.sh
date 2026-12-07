#!/usr/bin/env bash
# 行程當機（kill -9）：page cache 仍在，除 b0_truncate（truncate 後 write 前被殺會留下空檔）外，預期所有寫法 0 錯 →「一般測試看不出問題」。
# 用法：./killtest.sh [reps=200] > kill_results.csv
set -u
REPS=${1:-200}; OSX=${OSX:-/usr/local/bin/osx}; W=${WORK:-/var/tmp/osx-kill}
echo "cycle,variant,kind,status,acked,observed,lost_acked,bad_records,detail"
for r in $(seq "$REPS"); do
  "$OSX" setup "$W/data" "$W/ack" >/dev/null
  "$OSX" run "$W/data" "$W/ack" --interval-ms 2 >/dev/null 2>&1 &
  pid=$!
  sleep "$(awk -v x=$RANDOM 'BEGIN{printf "%.3f", 0.05 + x/32767*0.5}')"
  kill -9 $pid; wait $pid 2>/dev/null
  "$OSX" check "$W/data" "$W/ack" --cycle "$r" | tail -n +2
done
