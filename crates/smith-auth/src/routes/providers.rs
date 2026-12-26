//! Logging in with Google and others, and connecting them to an account.

use actix_web::http::header::LOCATION;
use actix_web::{HttpRequest, HttpResponse, ResponseError, web};
use serde::Deserialize;
use serde_json::json;

use super::answers::{Answer, done};
use super::routes::{AuthRoutes, Logins, Routes};
use crate::{AuthError, CurrentUser, Login, ProviderAnswer, ProviderOutcome, ProviderStart};

pub(super) fn routes(routes: &mut Routes<'_>) {
    routes.open("/providers", web::get().to(list));
    match routes.auth.logins {
        Logins::Cookies(_) => {
            routes.open("/providers/{provider}/login", web::get().to(go_to_provider));
            routes.open("/providers/{provider}/callback", web::get().to(come_back));
        }
        Logins::Tokens(_) => {
            routes.open("/providers/{provider}/login", web::post().to(start));
            routes.open("/providers/{provider}/callback", web::post().to(finish));
        }
    }
    routes.verified("/providers/{provider}/connect", web::post().to(connect));
    routes.verified(
        "/providers/{provider}/disconnect",
        web::post().to(disconnect),
    );
}

/// Which buttons to show.
async fn list(auth: web::Data<AuthRoutes>) -> Answer {
    let providers = auth.accounts.available_providers();
    let names: Vec<_> = providers.iter().map(|kind| kind.as_str()).collect();
    Ok(HttpResponse::Ok().json(names))
}

async fn start_login(
    auth: &AuthRoutes,
    provider: &str,
    req: &HttpRequest,
) -> Result<ProviderStart, AuthError> {
    let kind = auth.accounts.find_provider(provider)?;
    auth.accounts.start_provider_login(kind, auth.ip(req)).await
}

/// The page goes to this address, and the user comes back to the callback.
fn address(start: ProviderStart) -> Answer {
    Ok(HttpResponse::Ok()
        .cookie(start.cookie)
        .json(json!({ "url": start.url })))
}

// ---------- With cookies: a link that the browser follows, there and back ----------

async fn go_to_provider(
    auth: web::Data<AuthRoutes>,
    provider: web::Path<String>,
    req: HttpRequest,
) -> HttpResponse {
    match start_login(&auth, &provider, &req).await {
        Ok(start) => HttpResponse::Found()
            .insert_header((LOCATION, start.url))
            .cookie(start.cookie)
            .finish(),
        Err(err) => failed(&auth, &err),
    }
}

/// Finishes a login, or connecting a provider.
async fn come_back(
    auth: web::Data<AuthRoutes>,
    provider: web::Path<String>,
    answer: web::Query<ProviderAnswer>,
    req: HttpRequest,
) -> HttpResponse {
    let result = finish_in_browser(&auth, &provider, &answer, &req).await;
    result.unwrap_or_else(|err| failed(&auth, &err))
}

async fn finish_in_browser(
    auth: &AuthRoutes,
    provider: &str,
    answer: &ProviderAnswer,
    req: &HttpRequest,
) -> Answer {
    let kind = auth.accounts.find_provider(provider)?;
    let finished = auth.accounts.finish_provider_login(kind, answer, req);
    let finished = finished.await?;
    let status = match finished.outcome {
        ProviderOutcome::Connected => return Ok(back(auth, "status=connected")),
        ProviderOutcome::Registered => "status=registered",
        ProviderOutcome::LoggedIn => "status=logged_in",
    };
    let user = match finished.login {
        Login::Done(user) => user,
        // After the `#`, so that no server or log sees it. It is a hex string.
        Login::CodeNeeded(token) => {
            return Ok(back(auth, &format!("status=code_needed&token={token}")));
        }
    };
    let Logins::Cookies(config) = &auth.logins else {
        return Err(AuthError::Internal("this route needs cookies".into()));
    };
    let token = auth.accounts.start_session(&user, config.ttl).await?;
    let mut response = back(auth, status);
    let cookie = response.add_cookie(&config.cookie(token));
    cookie.map_err(|err| AuthError::Internal(err.to_string()))?;
    Ok(response)
}

/// Users see a page here and not JSON, so the page has to show the error.
fn failed(auth: &AuthRoutes, err: &AuthError) -> HttpResponse {
    let code = err.code();
    if err.status_code().is_server_error() {
        tracing::error!(error = %err, "login with a provider");
    }
    back(auth, &format!("status=error&code={code}"))
}

fn back(auth: &AuthRoutes, result: &str) -> HttpResponse {
    let page = format!("{}#{result}", auth.after_provider);
    HttpResponse::Found()
        .insert_header((LOCATION, page))
        .finish()
}

// ---------- With tokens: the app opens the address, and passes on what came back ----------

async fn start(
    auth: web::Data<AuthRoutes>,
    provider: web::Path<String>,
    req: HttpRequest,
) -> Answer {
    address(start_login(&auth, &provider, &req).await?)
}

/// Finishes a login, or connecting a provider.
async fn finish(
    auth: web::Data<AuthRoutes>,
    provider: web::Path<String>,
    answer: web::Json<ProviderAnswer>,
    req: HttpRequest,
) -> Answer {
    let kind = auth.accounts.find_provider(&provider)?;
    let finished = auth.accounts.finish_provider_login(kind, &answer, &req);
    let finished = finished.await?;
    if finished.outcome == ProviderOutcome::Connected {
        // They are logged in already.
        return Ok(HttpResponse::Ok().json(json!({ "status": "connected" })));
    }
    auth.continue_login(finished.login).await
}

// ---------- For users who are logged in ----------

#[derive(Deserialize)]
struct Form {
    password: Option<String>,
}

async fn connect(
    auth: web::Data<AuthRoutes>,
    user: CurrentUser,
    provider: web::Path<String>,
    form: web::Json<Form>,
) -> Answer {
    let kind = auth.accounts.find_provider(&provider)?;
    let password = form.password.as_deref();
    let start = auth.accounts.start_connecting(kind, &user, password);
    address(start.await?)
}

async fn disconnect(
    auth: web::Data<AuthRoutes>,
    user: CurrentUser,
    provider: web::Path<String>,
    form: web::Json<Form>,
) -> Answer {
    let kind = auth.accounts.find_provider(&provider)?;
    let password = form.password.as_deref();
    let removed = auth.accounts.disconnect_provider(kind, &user, password);
    removed.await?;
    done()
}
