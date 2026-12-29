//! Runs a generated app and sends it requests.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

pub struct Server {
    binary: PathBuf,
    project: PathBuf,
    process: Child,
    port: u16,
    output: Arc<Mutex<Vec<String>>>,
}

fn app_command(binary: &Path, project: &Path, port: u16) -> Command {
    let mut command = Command::new(binary);
    command
        .current_dir(project)
        .env("PORT", port.to_string())
        .env("DATABASE_URL", crate::mongodb_url())
        .env("DATABASE_NAME", format!("smith_e2e_{port}"));
    command
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

impl Server {
    /// Waits until the app prints a line starting with `prefix`, and returns the rest.
    pub fn wait_for_output(&self, prefix: &str) -> String {
        for _ in 0..100 {
            let lines = self.output.lock().unwrap();
            if let Some(rest) = lines.iter().rev().find_map(|l| l.strip_prefix(prefix)) {
                return rest.to_string();
            }
            drop(lines);
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("no output starting with {prefix:?}");
    }

    /// Waits for a line, and returns the one after the last of them.
    pub fn wait_for_line_after(&self, line: &str) -> String {
        for _ in 0..100 {
            let lines = self.output.lock().unwrap();
            let found = lines.iter().rposition(|l| l == line);
            if let Some(next) = found.and_then(|i| lines.get(i + 1)) {
                return next.clone();
            }
            drop(lines);
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("no line after {line:?}");
    }

    pub fn start(binary: &Path, project: &Path, settings: &[(&str, &str)]) -> Self {
        let port = TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .unwrap()
            .port();
        let mut process = app_command(binary, project, port)
            .env("BEHIND_PROXY", "true")
            .env("USERNAME_REQUIRED", "false")
            .env("ALLOWED_ORIGINS", "http://web.test")
            .env_remove("JWT_SECRET")
            .envs(settings.iter().copied())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let output = Arc::new(Mutex::new(vec![]));
        let stdout = BufReader::new(process.stdout.take().unwrap());
        let lines = output.clone();
        std::thread::spawn(move || {
            for line in stdout.lines().map_while(Result::ok) {
                println!("{line}");
                lines.lock().unwrap().push(line);
            }
        });
        let server = Self {
            binary: binary.into(),
            project: project.into(),
            process,
            port,
            output,
        };
        for _ in 0..100 {
            if TcpStream::connect(("127.0.0.1", port)).is_ok() {
                return server;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("{} did not start", binary.display());
    }

    /// Whether the app refuses to start with these settings.
    pub fn refuses(&self, settings: &[(&str, &str)]) -> bool {
        // The command fails for a missing user too, so look at the reason.
        !self.errors(settings).contains("no such user")
    }

    /// What the app prints as errors and warnings when it starts with these settings.
    pub fn errors(&self, settings: &[(&str, &str)]) -> String {
        let mut command = app_command(&self.binary, &self.project, self.port);
        let command = command.args(["make-admin", "nobody"]);
        let output = command.envs(settings.iter().copied()).output().unwrap();
        String::from_utf8_lossy(&output.stderr).into_owned()
    }

    /// Runs the app with arguments, on the same database. Returns whether it succeeded.
    pub fn command(&self, args: &[&str]) -> bool {
        let mut command = app_command(&self.binary, &self.project, self.port);
        command.args(args).status().unwrap().success()
    }

    /// Sends a request and returns the raw response head, status and JSON body.
    pub fn send(
        &self,
        method: &str,
        path: &str,
        headers: &str,
        body: Value,
    ) -> (String, u16, Value) {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(40)))
            .unwrap();
        let body = if body.is_null() {
            String::new()
        } else {
            body.to_string()
        };
        write!(
            stream,
            "{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n{headers}\r\n{body}",
            body.len()
        )
        .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        let (head, body) = response.split_once("\r\n\r\n").unwrap();
        let status = head.split(' ').nth(1).unwrap().parse().unwrap();
        (
            head.to_lowercase(),
            status,
            serde_json::from_str(body).unwrap_or(Value::Null),
        )
    }

    /// `credentials` is a complete header line, or empty.
    pub fn call(&self, method: &str, path: &str, credentials: &str, body: Value) -> (u16, Value) {
        let (_, status, body) = self.send(method, path, credentials, body);
        (status, body)
    }

    pub fn check_crud(&self, path: &str, token: &str) {
        let (status, body) = self.call("POST", path, token, json!({ "name": "ana" }));
        assert_eq!(status, 201, "{body}");
        let id = body["data"]["_id"]
            .as_str()
            .expect("created id")
            .to_string();
        let item = format!("{path}/{id}");

        let (status, body) = self.call("GET", path, token, Value::Null);
        assert_eq!((status, &body["data"][0]["name"]), (200, &json!("ana")));
        let (status, body) = self.call("PUT", &item, token, json!({ "name": "eva" }));
        assert_eq!((status, &body["data"]["name"]), (200, &json!("eva")));
        let (status, body) = self.call("GET", &item, token, Value::Null);
        assert_eq!((status, &body["data"]["name"]), (200, &json!("eva")));

        assert_eq!(self.call("POST", path, token, json!({ "name": "" })).0, 400);
        assert_eq!(self.call("DELETE", &item, token, Value::Null).0, 204);
        assert_eq!(self.call("GET", &item, token, Value::Null).0, 404);
        assert_eq!(self.call("DELETE", &item, token, Value::Null).0, 404);
        let garbage = format!("{path}/not-an-id");
        assert_eq!(self.call("GET", &garbage, token, Value::Null).0, 404);
    }
}
