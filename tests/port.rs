//! Runs the real server to check which port it listens on.

use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// Kills the server even when an assertion fails.
struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start(port: &str) -> Server {
    let child = Command::new(env!("CARGO_BIN_EXE_beerio"))
        .env("PORT", port)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    Server(child)
}

#[test]
fn listens_on_the_port_from_the_environment() {
    let port = TcpListener::bind("127.0.0.1:0")
        .and_then(|free| free.local_addr())
        .unwrap()
        .port();
    let _server = start(&port.to_string());

    let deadline = Instant::now() + Duration::from_secs(10);
    while TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(Instant::now() < deadline, "nothing listening on {port}");
        sleep(Duration::from_millis(20));
    }
}

#[test]
fn refuses_to_start_when_the_port_is_invalid() {
    let mut server = start("beer");

    let deadline = Instant::now() + Duration::from_secs(10);
    let status = loop {
        if let Some(status) = server.0.try_wait().unwrap() {
            break status;
        }
        assert!(Instant::now() < deadline, "server kept running");
        sleep(Duration::from_millis(20));
    };
    let stderr = std::io::read_to_string(server.0.stderr.take().unwrap()).unwrap();

    assert!(!status.success());
    assert!(
        stderr.contains("PORT") && stderr.contains("beer"),
        "{stderr}"
    );
}
