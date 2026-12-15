// Reuse Quartz's installer and its existing download lock. UIKit owns the UI.
use super::{check_download_floor, instance, meta, paths};
use std::ffi::{c_char, CString};
use std::sync::{Arc, Mutex, OnceLock};

static BUSY: OnceLock<Arc<Mutex<bool>>> = OnceLock::new();
pub(super) fn register(busy: Arc<Mutex<bool>>) {
    let _ = BUSY.set(busy);
}

// status: 0 progress, 1 finished, -1 failure. Text is borrowed until callback returns.
type Notify = extern "C" fn(i32, i32, *const c_char);
fn send(cb: Notify, status: i32, percent: i32, msg: &str) {
    let text = CString::new(msg.replace('\0', " ")).unwrap_or_default();
    cb(status, percent, text.as_ptr());
}

#[no_mangle]
pub extern "C" fn quartz_install_vanilla(cb: Notify) {
    let Some(lock) = BUSY.get() else {
        send(cb, -1, 0, "Quartz 存储尚未初始化");
        return;
    };
    {
        let mut busy = lock.lock().unwrap_or_else(|e| e.into_inner());
        if *busy {
            drop(busy);
            send(cb, -1, 0, "已有下载任务正在进行");
            return;
        }
        *busy = true;
    }
    tauri::async_runtime::spawn(async move {
        let task = tokio::spawn(async move {
            check_download_floor(&paths::game_root())?;
            let (tx, mut rx) = tokio::sync::mpsc::channel::<instance::DownloadProgress>(128);
            let client = meta::http_client();
            let install =
                tokio::spawn(
                    async move { instance::install_standard(&client, "1.20.1", tx).await },
                );
            let mut previous = (String::new(), -1);
            while let Some(ev) = rx.recv().await {
                let pct = (ev.percent as i32).min(99);
                if ev.stage == "pending" {
                    send(cb, 0, pct, &ev.file);
                    continue;
                }
                if !ev.done && ev.error.is_none() && (ev.stage != previous.0 || pct != previous.1) {
                    send(cb, 0, pct, &ev.stage);
                    previous = (ev.stage, pct);
                }
            }
            install
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| e.to_string())
        });
        let result = task.await.unwrap_or_else(|e| Err(e.to_string()));
        *lock.lock().unwrap_or_else(|e| e.into_inner()) = false;
        match result {
            Ok(()) => send(cb, 1, 100, "1.20.1"),
            Err(e) => send(cb, -1, 0, &e),
        }
    });
}
