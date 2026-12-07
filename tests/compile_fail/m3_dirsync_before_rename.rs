// 變異 M3：fsync 目錄在 rename 之前（W F D R）。Synced 狀態沒有 sync_dir。
use orderedstore::TempFile;
use std::path::Path;
fn main() {
    let s = TempFile::create(Path::new("cfg"), b"x").unwrap().sync().unwrap();
    let _d = s.sync_dir();
}
