// 偽造狀態：無法用結構字面值直接造出 TempFile<Synced>。
use orderedstore::{state::Synced, TempFile};
use std::marker::PhantomData;
fn main() {
    let f = std::fs::File::open("/dev/null").unwrap();
    let _t: TempFile<Synced> = TempFile { file: f, tmp: "a".into(), target: "b".into(), _state: PhantomData };
}
