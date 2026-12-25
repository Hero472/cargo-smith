use std::{env, io};

use {{crate_name}}::{features::auth, server};

#[actix_web::main]
async fn main() -> io::Result<()> {
    cargo_smith::Config::init();
    tracing_subscriber::fmt::init();

    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        [] => server::run().await,
        // Only someone with access to the server can run this.
        ["make-admin", name] => auth::service::make_admin(name).await,
        _ => Err(io::Error::other("usage: make-admin <username or email>")),
    }
}
