use cargo_smith::{DbError, Repository};

use super::model::{Create{{type}}, Update{{type}}, {{type}}};

pub async fn get_all(repo: &impl Repository<{{type}}>) -> Result<Vec<{{type}}>, DbError> {
    repo.find_all().await
}

pub async fn get_by_id(
    repo: &impl Repository<{{type}}>,
    id: &str,
) -> Result<Option<{{type}}>, DbError> {
    repo.find_by_id(id).await
}

pub async fn create(
    repo: &impl Repository<{{type}}>,
    data: Create{{type}},
) -> Result<{{type}}, DbError> {
    let item = {{type}} {
        id: None,
        name: data.name,
    };
    repo.create(&item).await
}

pub async fn update(
    repo: &impl Repository<{{type}}>,
    id: &str,
    data: Update{{type}},
) -> Result<Option<{{type}}>, DbError> {
    let Some(mut item) = repo.find_by_id(id).await? else {
        return Ok(None);
    };
    if let Some(name) = data.name {
        item.name = name;
    }
    let updated = repo.update(id, &item).await?;
    Ok(updated.then_some(item))
}

pub async fn delete(repo: &impl Repository<{{type}}>, id: &str) -> Result<bool, DbError> {
    repo.delete(id).await
}
