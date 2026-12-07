// 偽造持久化證明：Durable 的欄位是私有的。
use orderedstore::Durable;
fn main() {
    let _d = Durable { _private: () };
}
