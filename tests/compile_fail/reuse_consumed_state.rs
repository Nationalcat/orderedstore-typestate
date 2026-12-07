// 重複使用已被消耗的舊狀態：sync() 會 move 掉 Written，之後不能再用。
use orderedstore::TempFile;
use std::path::Path;
fn main() {
    let w = TempFile::create(Path::new("cfg"), b"x").unwrap();
    let _s = w.sync().unwrap();
    let _again = w.sync();
}
