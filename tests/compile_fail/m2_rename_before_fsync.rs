// 變異 M2：rename 在 fsync 之前（W R F D）。
use orderedstore::TempFile;
use std::path::Path;
fn main() {
    let t = TempFile::create(Path::new("cfg"), b"x").unwrap();
    let r = t.rename_over().unwrap();
    let _ = r.sync().unwrap().sync_dir();
}
