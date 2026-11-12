use cargo_smith::database::Repository;
use crate::features::{{name}}::model::{ {{name_pascal_case}}, Create{{name_pascal_case}}, Update{{name_pascal_case}} };

pub async fn get_all<R: Repository<{{name_pascal_case}}>>(repo: &R) -> Vec<{{name_pascal_case}}> {
    repo.find_all().await.unwrap_or_default()
}

pub async fn get_by_id<R: Repository<{{name_pascal_case}}>>(repo: &R, id: &str) -> Option<{{name_pascal_case}}> {
    repo.find_by_id(id).await.ok().flatten()
}

pub async fn create<R: Repository<{{name_pascal_case}}>>(repo: &R, data: Create{{name_pascal_case}}) -> Result<{{name_pascal_case}}, cargo_smith::common::errors::AppError> {
    let item = {{name_pascal_case}} {
        id: None,
        // map fields from data here
    };
    repo.create(&item).await.map_err(cargo_smith::common::errors::AppError::Database)?;
    Ok(item)
}

pub async fn update<R: Repository<{{name_pascal_case}}>>(repo: &R, id: &str, data: Update{{name_pascal_case}}) -> Result<Option<{{name_pascal_case}}>, cargo_smith::common::errors::AppError> {
    // TODO: fetch existing item, apply partial updates from `data`, then save
    let _ = (repo, id, data);
    Ok(None)
}

pub async fn delete<R: Repository<{{name_pascal_case}}>>(repo: &R, id: &str) -> Result<bool, cargo_smith::common::errors::AppError> {
    repo.delete(id).await.map_err(cargo_smith::common::errors::AppError::Database)
}