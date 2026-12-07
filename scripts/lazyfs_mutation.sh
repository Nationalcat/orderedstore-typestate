#!/usr/bin/env bash
# 以 LazyFS 對每個寫法（基線/變異/OrderedStore）系統化注入「當機＋遺失未 fsync 資料」。
# 需先在樹莓派上編譯 LazyFS（見 README_PI.md），並設定 LAZYFS_DIR。
#
# 用法：sudo LAZYFS_DIR=~/lazyfs ./lazyfs_mutation.sh [reps=20] > lazyfs_results.csv
set -u
REPS=${1:-20}
OSX=${OSX:-/usr/local/bin/osx}
LZ=${LAZYFS_DIR:?set LAZYFS_DIR to the lazyfs repo}/lazyfs
WORK=${WORK:-/var/tmp/osx-lazyfs}
MNT=$WORK/mnt; ROOT=$WORK/root; ACK=$WORK/ack; CFG=$WORK/lazyfs.toml
FIFO=$WORK/faults.fifo; DONE=$WORK/faults_done.fifo
mkdir -p "$MNT" "$ROOT" "$ACK"

cat > "$CFG" <<TOML
[faults]
fifo_path="$FIFO"
fifo_path_completed="$DONE"
[cache]
apply_eviction=false
[cache.simple]
custom_size="256mb"
blocks_per_page=1
[filesystem]
log_all_operations=false
logfile=""
TOML

mount_lz() {
  fusermount3 -uz "$MNT" 2>/dev/null || fusermount -uz "$MNT" 2>/dev/null
  rm -f "$FIFO" "$DONE"
  ( cd "$LZ" && "$LZ/scripts/mount-lazyfs.sh" -c "$CFG" -m "$MNT" -r "$ROOT" -s ) >"$WORK/mount.log" 2>&1
  for _ in $(seq 50); do [ -p "$FIFO" ] && mountpoint -q "$MNT" && return 0; sleep 0.1; done
  echo "lazyfs mount failed (see $WORK/mount.log)" >&2; cat "$WORK/mount.log" >&2; exit 1
}
umount_lz() { fusermount3 -uz "$MNT" 2>/dev/null || fusermount -uz "$MNT" 2>/dev/null; pkill -x lazyfs 2>/dev/null; sleep 0.3; }

# 隨機延遲（秒，小數），範圍 0.05~0.8
rdelay() { awk -v r=$RANDOM 'BEGIN{printf "%.3f", 0.05 + (r/32767)*0.75}'; }

CONFIG_VARIANTS="b0_truncate b1_no_fsync m1_no_file_fsync b2_no_dir_fsync m2_rename_before_fsync m3_dirsync_before_rename b3_manual b4_orderedstore"
LOG_VARIANTS="l0_no_fsync lm_commit_before_fsync l1_manual l2_orderedstore"

# 每種寫法的注入點：<mode>|<fault command 參數>
points_for() {
  local v=$1 d="/$1/"
  if [[ " $CONFIG_VARIANTS " == *" $v "* ]]; then
    echo "clear|"
    for t in before after; do
      echo "crash|timing=$t::op=write::from_rgx=${d}config.txt"
      echo "crash|timing=$t::op=fsync::from_rgx=${d}config.txt"
      echo "crash|timing=$t::op=rename::to_rgx=${d}config.txt\$"
    done
  else
    echo "clear|"
    for t in before after; do
      echo "crash|timing=$t::op=write::from_rgx=${d}sensor.log\$"
      echo "crash|timing=$t::op=fsync::from_rgx=${d}sensor.log\$"
      echo "crash|timing=$t::op=rename::to_rgx=${d}sensor.log.committed\$"
    done
  fi
}

echo "trial,mode,point,cycle,variant,kind,status,acked,observed,lost_acked,bad_records,detail"
trial=0
for v in $CONFIG_VARIANTS $LOG_VARIANTS; do
  while IFS='|' read -r mode spec; do
    for r in $(seq "$REPS"); do
      trial=$((trial+1))
      mount_lz
      "$OSX" setup "$MNT/data" "$ACK" --only "$v" >/dev/null || { echo "setup failed $v" >&2; continue; }
      "$OSX" run "$MNT/data" "$ACK" --only "$v" --interval-ms 5 >/dev/null 2>&1 &
      pid=$!
      sleep "$(rdelay)"
      if [ "$mode" = clear ]; then
        kill -STOP $pid
        echo "lazyfs::clear-cache" > "$FIFO"
        timeout 5 head -n1 "$DONE" >/dev/null 2>&1
        kill -9 $pid
      else
        echo "lazyfs::crash::$spec" > "$FIFO"
        # 等 LazyFS 自殺（工作負載會因 I/O 錯誤結束）；最多 3 秒
        for _ in $(seq 30); do kill -0 $pid 2>/dev/null || break; pgrep -x lazyfs >/dev/null || break; sleep 0.1; done
        kill -9 $pid 2>/dev/null
      fi
      wait $pid 2>/dev/null
      umount_lz
      mount_lz   # 重新掛載：只剩已持久化到底層的資料
      "$OSX" check "$MNT/data" "$ACK" --only "$v" --cycle "$r" | tail -n +2 | sed "s|^|$trial,$mode,\"$spec\",|"
      umount_lz
    done
  done < <(points_for "$v")
done
