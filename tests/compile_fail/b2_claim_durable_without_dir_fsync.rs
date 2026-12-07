// 基線 B2：少了 fsync 目錄卻宣稱完成。確認函式要求 Durable，Renamed 給不出來。
use orderedstore::{Durable, TempFile};
use std::path::Path;
fn report_done(_proof: Durable) {}
fn main() {
    let r = TempFile::create(Path::new("cfg"), b"x").unwrap().sync().unwrap().rename_over().unwrap();
    report_done(r);
}
