#[actix_web::main]
async fn main() -> std::io::Result<()> {
    cargo_smith::Config::init();
    tracing_subscriber::fmt::init();

    {{crate_name}}::server::run().await
}
