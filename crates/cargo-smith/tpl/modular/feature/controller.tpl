use actix_web::{Responder, web};
use cargo_smith::{ApiResponse, AppError, MongoRepository, ValidatedJson};

use super::model::{Create{{type}}, Update{{type}}, {{type}}};
use super::service;

type Repo = web::Data<MongoRepository<{{type}}>>;

pub async fn get_all(repo: Repo) -> Result<impl Responder, AppError> {
    let items = service::get_all(repo.get_ref()).await?;
    Ok(ApiResponse::ok("{{route}} retrieved", items))
}

pub async fn get_by_id(repo: Repo, id: web::Path<String>) -> Result<impl Responder, AppError> {
    let item = service::get_by_id(repo.get_ref(), &id)
        .await?
        .ok_or_else(|| not_found(&id))?;
    Ok(ApiResponse::ok("{{route}} retrieved", item))
}

pub async fn create(
    repo: Repo,
    body: ValidatedJson<Create{{type}}>,
) -> Result<impl Responder, AppError> {
    let item = service::create(repo.get_ref(), body.into_inner()).await?;
    Ok(ApiResponse::created("{{route}} created", item))
}

pub async fn update(
    repo: Repo,
    id: web::Path<String>,
    body: ValidatedJson<Update{{type}}>,
) -> Result<impl Responder, AppError> {
    let item = service::update(repo.get_ref(), &id, body.into_inner())
        .await?
        .ok_or_else(|| not_found(&id))?;
    Ok(ApiResponse::ok("{{route}} updated", item))
}

pub async fn delete(repo: Repo, id: web::Path<String>) -> Result<impl Responder, AppError> {
    if service::delete(repo.get_ref(), &id).await? {
        Ok(ApiResponse::<()>::no_content())
    } else {
        Err(not_found(&id))
    }
}

fn not_found(id: &str) -> AppError {
    AppError::NotFound(format!("{{route}} {id} not found"))
}
