use orderedstore::AppendLog;
fn main() {
    let p = std::env::temp_dir().join("os-pass-log");
    let mut log = AppendLog::open(&p).unwrap();
    let _d = log.append(1, b"a").unwrap().append(2, b"b").unwrap().sync().unwrap().commit().unwrap();
    let _d = log.append(3, b"c").unwrap().sync().unwrap().commit().unwrap();
}
