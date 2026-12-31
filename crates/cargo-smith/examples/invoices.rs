//! Two companies share an app, and neither sees the invoices of the other.
//!
//! `TokenData` puts the company into the token, so requests don't look it up.
//! `OwnedRepository` makes it impossible to forget it in a query.
//!
//! ```text
//! MONGODB_URL=mongodb://localhost:27017 cargo run -p cargo-smith --example invoices
//! ```
//!
//! It uses a database named `smith_example_invoices`, and deletes it at the end.

use std::error::Error;

use actix_web::http::StatusCode;
use actix_web::test::{TestRequest, call_service, init_service, read_body_json};
use actix_web::{App, HttpRequest, Responder, web};
use cargo_smith::{
    Accounts, ApiResponse, AppError, AuthError, AuthService, CurrentUser, Db, JwtMiddleware,
    MongoRepository, MongoSessions, MongoUsers, OwnedRepository, Registration, Repository, Role,
    TokenData, UserRecord, async_trait, client_ip, generate_secret,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

// ---------- 1. What goes into the token ----------

#[derive(Serialize, Deserialize)]
struct MyData {
    company_id: String,
}

/// Your own collection: which company each user belongs to.
#[derive(Serialize, Deserialize)]
struct Member {
    /// The ID of the user, so each one has a single company.
    #[serde(rename = "_id")]
    user_id: String,
    company_id: String,
}

struct Companies {
    members: MongoRepository<Member>,
}

#[async_trait]
impl TokenData for Companies {
    type Data = MyData;

    /// Runs at login and when tokens are refreshed, not on every request.
    async fn load(&self, user: &UserRecord) -> Result<MyData, AuthError> {
        let member = self.members.find_by_id(&user.id).await?;
        let member = member.ok_or(AuthError::Forbidden("no company yet".into()))?;
        Ok(MyData {
            company_id: member.company_id,
        })
    }
}

// ---------- 2. Data that belongs to a company ----------

#[derive(Serialize, Deserialize)]
struct Invoice {
    #[serde(rename = "_id")]
    id: Option<String>,
    company_id: String,
    total: f64,
}

#[derive(Deserialize)]
struct CreateInvoice {
    total: f64,
}

type Invoices = web::Data<OwnedRepository<Invoice>>;

// ---------- 3. The handlers ----------

async fn list(user: CurrentUser, invoices: Invoices) -> Result<impl Responder, AppError> {
    let my: MyData = user.read_data()?;
    // `invoices.find_all()` would not compile.
    let items = invoices.of(my.company_id).find_all().await?;
    Ok(ApiResponse::ok("invoices", items))
}

async fn create(
    user: CurrentUser,
    invoices: Invoices,
    body: web::Json<CreateInvoice>,
) -> Result<impl Responder, AppError> {
    let my: MyData = user.read_data()?;
    let invoice = Invoice {
        id: None,
        company_id: my.company_id.clone(),
        total: body.total,
    };
    let created = invoices.of(my.company_id).create(&invoice).await?;
    Ok(ApiResponse::created("invoice created", created))
}

async fn find(
    user: CurrentUser,
    invoices: Invoices,
    id: web::Path<String>,
) -> Result<impl Responder, AppError> {
    let my: MyData = user.read_data()?;
    let invoice = invoices.of(my.company_id).find_by_id(&id).await?;
    let invoice = invoice.ok_or_else(|| AppError::NotFound("invoice not found".into()))?;
    Ok(ApiResponse::ok("invoice", invoice))
}

#[derive(Deserialize)]
struct Login {
    username: String,
    password: String,
}

/// Nothing special here: `issue_tokens` calls `Companies::load`.
async fn login(
    req: HttpRequest,
    accounts: web::Data<Accounts>,
    auth: web::Data<AuthService>,
    body: web::Json<Login>,
) -> Result<impl Responder, AppError> {
    let ip = client_ip(&req, false);
    let user = accounts.login(&body.username, &body.password, ip).await?;
    let user = user.into_user()?;
    let tokens = accounts.issue_tokens(&auth, &user).await?;
    Ok(ApiResponse::ok("login successful", tokens))
}

fn routes(cfg: &mut web::ServiceConfig, auth: &AuthService) {
    cfg.route("/login", web::post().to(login)).service(
        web::scope("/invoices")
            .wrap(JwtMiddleware::new(auth.clone()))
            .route("", web::get().to(list))
            .route("", web::post().to(create))
            .route("/{id}", web::get().to(find)),
    );
}

// ---------- 4. Setting it up, and trying it ----------

#[actix_web::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let db = Db::connect(&std::env::var("MONGODB_URL")?, "smith_example_invoices").await?;
    let database = db.client.database(&db.db_name);
    database.drop().await?;

    let auth = AuthService::new(generate_secret())?;
    let accounts = Accounts::builder(MongoUsers::new(&db).await?, MongoSessions::new(&db).await?)
        .with_token_data(Companies {
            members: db.collection("members"),
        })
        .build()?;
    let invoices = db.collection::<Invoice>("invoices").owned_by("company_id");

    // Ana works at company 42, and Bob at 43.
    for (username, company_id) in [("ana", "42"), ("bob", "43")] {
        let registration = Registration {
            username: Some(username.into()),
            email: None,
            password: "correct horse".into(),
            ..Default::default()
        };
        let user = accounts
            .as_system()
            .create_user(registration, Role::USER)
            .await?;
        let member = Member {
            user_id: user.id,
            company_id: company_id.into(),
        };
        db.collection("members").create(&member).await?;
    }

    // A real app would start an `HttpServer` with the same `App`.
    let app = App::new()
        .app_data(web::Data::new(accounts))
        .app_data(web::Data::new(auth.clone()))
        .app_data(web::Data::new(invoices))
        .configure(|cfg| routes(cfg, &auth));
    let app = init_service(app).await;
    let call = async |request: TestRequest, token: &str| -> (StatusCode, Value) {
        let bearer = ("Authorization", format!("Bearer {token}"));
        let request = request.insert_header(bearer).to_request();
        let response = call_service(&app, request).await;
        (response.status(), read_body_json(response).await)
    };
    let login = async |username: &str| {
        let body = json!({ "username": username, "password": "correct horse" });
        let request = TestRequest::post().uri("/login").set_json(body);
        let (_, answer) = call(request, "").await;
        answer["data"]["access_token"]
            .as_str()
            .unwrap_or("")
            .to_string()
    };

    let (ana, bob) = (login("ana").await, login("bob").await);
    // Bob tries to create it for Ana's company. The extra field has no effect.
    let body = json!({ "total": 300.0, "company_id": "42" });
    let request = TestRequest::post().uri("/invoices").set_json(body);
    let (status, answer) = call(request, &bob).await;
    println!("Bob creates an invoice:    {status} {}", answer["data"]);
    assert_eq!(answer["data"]["company_id"], "43");
    let uri = format!("/invoices/{}", answer["data"]["_id"].as_str().unwrap_or(""));

    let (status, answer) = call(TestRequest::get().uri(&uri), &bob).await;
    println!("Bob opens it:              {status} {}", answer["data"]);
    assert_eq!(status, StatusCode::OK);

    let (status, answer) = call(TestRequest::get().uri(&uri), &ana).await;
    println!("Ana opens Bob's invoice:   {status} {}", answer["message"]);
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, answer) = call(TestRequest::get().uri("/invoices"), &ana).await;
    println!("Ana lists her invoices:    {status} {}", answer["data"]);
    assert_eq!(answer["data"], json!([]));

    database.drop().await?;
    Ok(())
}
