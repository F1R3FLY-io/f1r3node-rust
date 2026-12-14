#![cfg(all(unix, feature = "cbc-casper"))]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

#[test]
fn an_occupied_mempool_socket_fails_startup_before_bootstrap() {
    let dir = tempfile::tempdir().unwrap();
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let socket = dir.path().join("mempool.sock");
    fs::write(&socket, b"operator file").unwrap();
    let config = dir.path().join("node.conf");
    fs::write(
        &config,
        format!(
            "api-server.mempool-admin-socket = \"{}\"\n",
            socket.display()
        ),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_node"))
        .args([
            "run",
            "--host=127.0.0.1",
            "--no-upnp",
            "--allow-private-addresses",
            "--api-host=127.0.0.1",
            "--api-port-http=0",
            "--api-port-admin-http=0",
            "--api-port-grpc-external=0",
            "--api-port-grpc-internal=0",
            "--protocol-port=0",
            "--discovery-port=0",
            "--config-file",
        ])
        .arg(&config)
        .arg("--data-dir")
        .arg(dir.path().join("data"))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let logs = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        logs.contains("Failed to bind mempool admin socket"),
        "{logs}"
    );
    assert_eq!(fs::read(socket).unwrap(), b"operator file");
}
