#![cfg(unix)]
//! The relay a sandboxed harness starts.
use std::{process::Stdio, time::Duration};
use tokio::{io::AsyncWriteExt, net::UnixListener, process::Command, time::timeout};

#[tokio::test]
async fn it_ends_when_the_runner_closes_the_connection() {
    let socket = std::env::temp_dir().join(format!("age-relay-{}", std::process::id()));
    let _ = std::fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_makria-mcp"))
        .arg("--relay")
        .arg(&socket)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    // The harness keeps this open.
    let _stdin = child.stdin.take().unwrap();
    let (mut stream, _) = listener.accept().await.unwrap();
    stream.write_all(b"answer\n").await.unwrap();
    drop(stream);
    let out = timeout(Duration::from_secs(10), child.wait_with_output())
        .await
        .expect("still running")
        .unwrap();
    assert!(out.status.success());
    assert_eq!(out.stdout, b"answer\n");
    std::fs::remove_file(&socket).unwrap();
}
