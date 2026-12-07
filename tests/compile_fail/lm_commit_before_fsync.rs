// 紀錄變異：先更新確認位置再 fsync。Pending 沒有 commit。
use orderedstore::AppendLog;
use std::path::Path;
fn main() {
    let mut log = AppendLog::open(Path::new("s.log")).unwrap();
    let _ = log.append(1, b"x").unwrap().commit();
}
