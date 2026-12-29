//! Sends an email from a generated app to a fake SMTP server.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::time::Duration;

use serde_json::json;

use crate::server::Server;

pub fn check(binary: &Path, project: &Path) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    let inbox = std::thread::spawn(move || receive(&listener));
    let app = Server::start(
        binary,
        project,
        &[
            ("MAIL_FROM", "My App <no-reply@example.com>"),
            ("SMTP_HOST", "localhost"),
            ("SMTP_PORT", &port),
        ],
    );

    let ana = json!({ "username": "ana", "email": "ana@example.com", "password": "correct horse" });
    let (status, _) = app.call("POST", "/auth/register", "", ana);
    assert!((200..300).contains(&status), "{status}");

    let email = inbox.join().unwrap();
    for expected in [
        "RCPT TO:<ana@example.com>",
        "Subject: Confirm your email",
        "text/plain",
        "text/html",
        "Hi ana,",
    ] {
        assert!(email.contains(expected), "no {expected:?} in {email}");
    }

    let microsoft = ("MICROSOFT_TENANT_ID", "tenant");
    let host = ("SMTP_HOST", "smtp.example.com");
    assert!(!app.refuses(&[]));
    assert!(app.refuses(&[microsoft]), "incomplete");
    assert!(app.refuses(&[host]), "incomplete");
    assert!(app.refuses(&[host, microsoft]), "both");

    let complete = [
        host,
        ("SMTP_USERNAME", "me@example.com"),
        ("SMTP_PASSWORD", "secret"),
        ("MAIL_FROM", "me@example.com"),
    ];
    let warning = "Warning: links in emails go to";
    assert!(!app.errors(&[]).contains(warning), "only printed");
    assert!(app.errors(&complete).contains(warning));
    let online = [&complete[..], &[("APP_URL", "https://example.com")]].concat();
    let errors = app.errors(&online);
    assert!(
        errors.contains("no such user") && !errors.contains(warning),
        "{errors}"
    );
}

/// Takes one email and returns everything the server was told.
fn receive(listener: &TcpListener) -> String {
    let (mut stream, _) = listener.accept().unwrap();
    let timeout = Some(Duration::from_secs(20));
    stream.set_read_timeout(timeout).unwrap();
    let lines = BufReader::new(stream.try_clone().unwrap()).lines();
    let mut told = String::new();
    let mut in_email = false;
    stream.write_all(b"220 fake\r\n").unwrap();
    for line in lines.map_while(Result::ok) {
        told.push_str(&line);
        told.push('\n');
        let answer = match line.as_str() {
            "." => {
                stream.write_all(b"250 taken\r\n").unwrap();
                return told;
            }
            _ if in_email => continue,
            "DATA" => {
                in_email = true;
                "354 go on"
            }
            _ => "250 ok",
        };
        stream
            .write_all(format!("{answer}\r\n").as_bytes())
            .unwrap();
    }
    panic!("the email did not arrive: {told}");
}
