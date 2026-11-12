use actix_web::{web, Responder};
use cargo_smith::common::response::ApiResponse;
use cargo_smith::common::extractors::validated::ValidatedJson;
use cargo_smith::database::mongo::MongoRepository;
use crate::features::{{name}}::service;
use crate::features::{{name}}::model::{ {{name_pascal_case}}, Create{{name_pascal_case}}, Update{{name_pascal_case}} };

pub async fn get_all(repo: web::Data<MongoRepository<{{name_pascal_case}}>>) -> impl actix_web::Responder {
    let data = service::get_all(repo.get_ref()).await;
    ApiResponse::ok("{{name}} retrieved", data)
}

pub async fn get_by_id(path: web::Path<String>, repo: web::Data<MongoRepository<{{name_pascal_case}}>>) -> impl actix_web::Responder {
    let id = path.into_inner();
    match service::get_by_id(repo.get_ref(), &id).await {
        Some(item) => ApiResponse::ok(format!("{{name_pascal_case}} {} retrieved", id), item),
        None => ApiResponse::not_found(format!("{{name_pascal_case}} {} not found", id)),
    }
}

pub async fn create(body: ValidatedJson<Create{{name_pascal_case}}>, repo: web::Data<MongoRepository<{{name_pascal_case}}>>) -> impl actix_web::Responder {
    match service::create(repo.get_ref(), body.into_inner()).await {
        Ok(new_item) => ApiResponse::created("{{name}} created", new_item),
        Err(e) => ApiResponse::internal_error(e.to_string()),
    }
}

pub async fn update(path: web::Path<String>, body: ValidatedJson<Update{{name_pascal_case}}>, repo: web::Data<MongoRepository<{{name_pascal_case}}>>) -> impl actix_web::Responder {
    let id = path.into_inner();
    match service::update(repo.get_ref(), &id, body.into_inner()).await {
        Ok(Some(item)) => ApiResponse::ok(format!("{{name_pascal_case}} {} updated", id), item),
        Ok(None) => ApiResponse::not_found(format!("{{name_pascal_case}} {} not found", id)),
        Err(e) => ApiResponse::internal_error(e.to_string()),
    }
}

pub async fn delete(path: web::Path<String>, repo: web::Data<MongoRepository<{{name_pascal_case}}>>) -> impl actix_web::Responder {
    let id = path.into_inner();
    match service::delete(repo.get_ref(), &id).await {
        Ok(true) => ApiResponse::<()>::no_content("{{name}} deleted"),
        Ok(false) => ApiResponse::not_found(format!("{{name_pascal_case}} {} not found", id)),
        Err(e) => ApiResponse::internal_error(e.to_string()),
    }
}