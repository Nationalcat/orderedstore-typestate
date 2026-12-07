// 紀錄變異：一批尚未完成時又從 log 開新的一批（兩批交錯，確認位置會錯亂）。
use orderedstore::AppendLog;
use std::path::Path;
fn main() {
    let mut log = AppendLog::open(Path::new("s.log")).unwrap();
    let p = log.append(1, b"x").unwrap();
    let _q = log.append(2, b"y").unwrap();
    let _ = p.sync();
}
