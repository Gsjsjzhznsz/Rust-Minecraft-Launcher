#![cfg(target_os = "ios")]
use quartz_core::{
    download::{DownloadTask, Source},
    instance::execute_download_plan,
};
use std::{
    io::{Read, Write},
    net::TcpListener,
};
#[tokio::test]
async fn retry_after_missing_headers() {
    let s = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = s.local_addr().unwrap();
    let dest = std::env::temp_dir().join(format!("q7c-{}", std::process::id()));
    std::thread::spawn(move || {
        let (_silent, _) = s.accept().unwrap();
        let (mut reply, _) = s.accept().unwrap();
        let mut buf = [0; 2048];
        reply.read(&mut buf).unwrap();
        reply
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK")
            .unwrap();
    });
    let task = DownloadTask {
        label: "lib:test".into(),
        source: Source::Url(format!("http://{addr}/test.jar")),
        dest: dest.clone(),
        size: Some(2),
        hash: None,
    };
    let (tx, mut rx) = tokio::sync::mpsc::channel(64);
    tokio::time::timeout(
        std::time::Duration::from_secs(25),
        execute_download_plan(vec![task], &tx),
    )
    .await
    .unwrap()
    .unwrap();
    drop(tx);
    let mut pending = false;
    let mut done = false;
    while let Some(ev) = rx.recv().await {
        pending |= ev.stage == "pending" && ev.file.contains("lib:test");
        done = ev.done;
    }
    assert!(pending && done);
    assert_eq!(std::fs::read(&dest).unwrap(), b"OK");
    std::fs::remove_file(dest).unwrap();
}
