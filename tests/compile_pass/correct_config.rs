use orderedstore::{atomic_update, Durable, TempFile};
use std::path::Path;
fn report_done(_proof: Durable) {}
fn main() {
    let p = std::env::temp_dir().join("os-pass-cfg");
    let d = TempFile::create(&p, b"v1").unwrap().sync().unwrap().rename_over().unwrap().sync_dir().unwrap();
    report_done(d);
    report_done(atomic_update(Path::new(&p), b"v2").unwrap());
}
