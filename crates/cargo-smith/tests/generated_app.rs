//! Generates projects, compiles them, and calls them over HTTP.
//!
//! Needs a MongoDB server, given in `MONGODB_URL`:
//!
//! ```text
//! docker run --rm -p 27017:27017 mongo:7
//! MONGODB_URL=mongodb://localhost:27017 cargo test --test generated_app -- --ignored
//! ```

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::Duration;

use serde_json::{Value, json};

struct Server {
    process: Child,
    port: u16,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

impl Server {
    fn start(binary: &Path, project: &Path) -> Self {
        let port = TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .unwrap()
            .port();
        let process = Command::new(binary)
            .current_dir(project)
            .env("PORT", port.to_string())
            .env("DATABASE_URL", mongodb_url())
            .env("DATABASE_NAME", format!("smith_e2e_{port}"))
            .env_remove("JWT_SECRET")
            .spawn()
            .unwrap();
        let server = Self { process, port };
        for _ in 0..100 {
            if TcpStream::connect(("127.0.0.1", port)).is_ok() {
                return server;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("{} did not start", binary.display());
    }

    /// Sends a request and returns the raw response head, status and JSON body.
    fn send(&self, method: &str, path: &str, headers: &str, body: Value) -> (String, u16, Value) {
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

    fn call(&self, method: &str, path: &str, token: &str, body: Value) -> (u16, Value) {
        let headers = if token.is_empty() {
            String::new()
        } else {
            format!("Authorization: Bearer {token}\r\n")
        };
        let (_, status, body) = self.send(method, path, &headers, body);
        (status, body)
    }

    fn check_crud(&self, path: &str, token: &str) {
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

fn mongodb_url() -> String {
    std::env::var("MONGODB_URL").expect("set MONGODB_URL to run this test")
}

fn run(command: &mut Command) {
    let status = command.status().unwrap();
    assert!(status.success(), "{command:?} failed");
}

/// Generates `plain` and `secure` apps in one workspace and compiles them.
fn build_apps() -> (PathBuf, PathBuf) {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("apps");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let smith = env!("CARGO_BIN_EXE_cargo-smith");
    let new = ["new", "--local"];
    run(Command::new(smith).args(new).arg("plain").current_dir(&dir));
    run(Command::new(smith)
        .args(new)
        .args(["secure-app", "--auth"])
        .current_dir(&dir));
    for (app, feature) in [
        ("plain", "users"),
        ("secure-app", "users"),
        ("secure-app", "user-profile"),
    ] {
        run(Command::new(smith)
            .args(["add", "feature", feature])
            .current_dir(dir.join(app)));
    }

    // Same dependency versions and target directory as this repository, so
    // most of the build is already cached.
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    fs::copy(repo.join("Cargo.lock"), dir.join("Cargo.lock")).unwrap();
    fs::write(
        dir.join("Cargo.toml"),
        "[workspace]\nresolver = \"3\"\nmembers = [\"plain\", \"secure-app\"]\n",
    )
    .unwrap();
    let target = Path::new(env!("CARGO_TARGET_TMPDIR")).parent().unwrap();
    let cargo = |args: &[&str]| {
        run(Command::new(env!("CARGO"))
            .args(args)
            .current_dir(&dir)
            .env("CARGO_TARGET_DIR", target));
    };
    cargo(&["fmt", "--check", "-p", "plain", "-p", "secure-app"]);
    cargo(&["clippy", "--workspace", "--", "-D", "warnings"]);
    cargo(&["build", "--workspace"]);
    (dir, target.join("debug"))
}

#[test]
#[ignore = "compiles two projects and needs MONGODB_URL"]
fn generated_apps_work() {
    mongodb_url();
    let (dir, bin) = build_apps();
    let binary = |name| bin.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));

    let plain = Server::start(&binary("plain"), &dir.join("plain"));
    assert_eq!(plain.call("GET", "/health", "", Value::Null).0, 200);
    plain.check_crud("/users", "");

    let project = dir.join("secure-app");
    let secure = Server::start(&binary("secure-app"), &project);
    assert_eq!(secure.call("GET", "/health", "", Value::Null).0, 200);
    assert_eq!(secure.call("GET", "/users", "", Value::Null).0, 401);
    assert_eq!(secure.call("GET", "/users", "garbage", Value::Null).0, 401);

    let env = fs::read_to_string(project.join(".env")).unwrap();
    let password = env
        .lines()
        .find_map(|l| l.strip_prefix("DEV_PASSWORD="))
        .unwrap();
    let login = |password: &str| {
        let body = json!({ "username": "admin", "password": password });
        secure.call("POST", "/auth/login", "", body)
    };
    assert_eq!(login("wrong").0, 401);
    let (status, body) = login(password);
    assert_eq!(status, 200, "{body}");
    let access = body["data"]["access_token"].as_str().unwrap();
    let refresh = body["data"]["refresh_token"].as_str().unwrap();

    secure.check_crud("/users", access);
    secure.check_crud("/user-profile", access);

    // Refresh tokens only work for refreshing, and access tokens don't.
    assert_eq!(secure.call("GET", "/users", refresh, Value::Null).0, 401);
    let renew = |token| {
        let body = json!({ "refresh_token": token });
        secure.call("POST", "/auth/refresh", "", body)
    };
    assert_eq!(renew(access).0, 401);
    let (status, body) = renew(refresh);
    assert_eq!(status, 200);
    let renewed = body["data"]["access_token"].as_str().unwrap();
    assert_eq!(secure.call("GET", "/users", renewed, Value::Null).0, 200);

    // Browsers send preflight requests without a token, and need CORS headers on errors.
    let preflight = "Origin: http://x.test\r\nAccess-Control-Request-Method: GET\r\n\
                     Access-Control-Request-Headers: authorization\r\n";
    let (_, status, _) = secure.send("OPTIONS", "/users", preflight, Value::Null);
    assert_eq!(status, 200);
    let (head, status, _) = secure.send("GET", "/users", "Origin: http://x.test\r\n", Value::Null);
    assert_eq!(status, 401);
    assert!(head.contains("access-control-allow-origin"), "{head}");
}
