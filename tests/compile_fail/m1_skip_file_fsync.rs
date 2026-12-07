// 變異 M1：少了 fsync 暫存檔（W R D）。Written 狀態沒有 rename_over。
use orderedstore::TempFile;
use std::path::Path;
fn main() {
    let t = TempFile::create(Path::new("cfg"), b"x").unwrap();
    let _ = t.rename_over().unwrap().sync_dir();
}
