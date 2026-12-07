#!/usr/bin/env bash
# RQ3：延遲、吞吐與 SD 卡寫入量。每組 5 次。用法：sudo ./bench.sh > bench.csv
set -u
OSX=${OSX:-/usr/local/bin/osx}; DIR=${DIR:-/var/tmp/osx-bench}; DEV=${DEV:-mmcblk0}
echo performance | tee /sys/devices/system/cpu/cpu*/cpufreq/scaling_governor >/dev/null 2>&1
echo "rep,variant,n,batch,p50_ms,p99_ms,max_ms,ops_per_s,records_per_s,device_bytes_written"
for rep in 1 2 3 4 5; do
  for v in b0_truncate b1_no_fsync b2_no_dir_fsync b3_manual b4_orderedstore; do
    "$OSX" bench "$v" "$DIR" --n 500 --dev "$DEV" | tail -1 | sed "s/^/$rep,/"
  done
  for b in 1 10 100; do
    for v in l0_no_fsync l1_manual l2_orderedstore; do
      "$OSX" bench "$v" "$DIR" --n 2000 --batch $b --dev "$DEV" | tail -1 | sed "s/^/$rep,/"
    done
  done
done
