//! A dictation hushes say: what an agent is saying stops as the user
//! starts to speak.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;

/// Plenty on loopback; with say not running, the connection is refused at
/// once anyway.
const CONNECT: Duration = Duration::from_millis(200);
/// How long say has to answer.
const REPLY: Duration = Duration::from_secs(1);

/// Ask say on `port` to stop speaking, without waiting for it. A thread
/// the OS refuses is no reason to stop the dictation: it is logged.
pub fn say(port: u16) {
    let spawned = std::thread::Builder::new()
        .name("hush".into())
        .spawn(move || {
            if let Err(e) = post(port) {
                tracing::debug!("say did not answer the hush: {e}");
            }
        });
    if let Err(e) = spawned {
        tracing::debug!("say was not hushed: {e}");
    }
}

/// `POST /hush`, then wait for say's answer. say refuses any `Host` but
/// its own address and port.
pub(crate) fn post(port: u16) -> std::io::Result<()> {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream = TcpStream::connect_timeout(&address, CONNECT)?;
    stream.set_read_timeout(Some(REPLY))?;
    let request = format!(
        "POST /hush HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(request.as_bytes())?;
    // With `Connection: close`, say closes it once it has answered.
    stream.read_to_end(&mut Vec::new())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hushing_posts_to_say_s_port() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        // The connection waits in the backlog; the reply times out unanswered.
        let _ = post(port);
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0u8; 512];
        let n = std::io::Read::read(&mut stream, &mut request).unwrap();
        let request = String::from_utf8_lossy(&request[..n]);
        assert!(request.starts_with("POST /hush HTTP/1.1\r\n"), "{request}");
        assert!(
            request.contains(&format!("\r\nHost: 127.0.0.1:{port}\r\n")),
            "{request}"
        );
    }

    #[test]
    fn nothing_listening_is_no_error_worth_waiting_for() {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let started = std::time::Instant::now();
        assert!(post(port).is_err());
        assert!(started.elapsed() < std::time::Duration::from_millis(500));
    }
}
