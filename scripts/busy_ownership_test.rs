// 模拟 lib.rs runtime_import_pack 的 busy Arc 所有权模式：
// busy 进 spawn(async move) 后，handle.await 的 Err 分支仍需使用 busy。
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let busy = Arc::new(AtomicBool::new(true));
    let busy_in = busy.clone();
    let handle = tokio::spawn(async move {
        busy_in.store(false, Ordering::SeqCst);
        "ok"
    });
    match handle.await {
        Ok(inner) => println!("ok branch: {inner}, busy={}", busy.load(Ordering::SeqCst)),
        Err(e) => {
            busy.store(false, Ordering::SeqCst);
            println!("err branch: {e}");
        }
    }
}
