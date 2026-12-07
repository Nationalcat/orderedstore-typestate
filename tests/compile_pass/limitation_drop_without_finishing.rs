// 已知限制：Rust 是 affine 而非 linear type，直接丟掉未完成的物件可以編譯
// （只會有 must_use 警告）。只要程式不宣稱完成（不需要 Durable），型別系統就攔不住。
use orderedstore::TempFile;
fn main() {
    let p = std::env::temp_dir().join("os-pass-drop");
    let r = TempFile::create(&p, b"x").unwrap().sync().unwrap().rename_over().unwrap();
    drop(r);
}
