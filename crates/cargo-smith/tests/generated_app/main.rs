//! Generates projects, compiles them, and calls them over HTTP.
//!
//! Needs a MongoDB server, given in `MONGODB_URL`:
//!
//! ```text
//! docker run --rm -p 27017:27017 mongo:7
//! MONGODB_URL=mongodb://localhost:27017 cargo test --test generated_app -- --ignored
//! ```

mod accounts;
mod emails;
mod jwt;
mod plain;
mod projects;
mod server;
mod session;

use projects::build_apps;
use server::Server;

fn mongodb_url() -> String {
    std::env::var("MONGODB_URL").expect("set MONGODB_URL to run this test")
}

#[test]
#[ignore = "compiles three projects and needs MONGODB_URL"]
fn generated_apps_work() {
    mongodb_url();
    let (dir, bin) = build_apps();
    let start = |name: &str| {
        let binary = bin.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        Server::start(&binary, &dir.join(name), &[])
    };
    let jwt_app = bin.join(format!("jwt-app{}", std::env::consts::EXE_SUFFIX));
    std::thread::scope(|scope| {
        scope.spawn(|| plain::check(&start("plain")));
        scope.spawn(|| jwt::check(&start("jwt-app"), &dir.join("jwt-app")));
        scope.spawn(|| session::check(&start("session-app")));
        scope.spawn(|| emails::check(&jwt_app, &dir.join("jwt-app")));
    });
}
