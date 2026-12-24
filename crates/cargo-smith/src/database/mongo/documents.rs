//! Converts between models and stored documents.

use mongodb::bson::{self, Bson, Document, oid::ObjectId};
use serde::{Serialize, de::DeserializeOwned};

use crate::database::DbError;

/// Converts an ID to an `ObjectId` when it looks like one, else keeps the string.
pub fn id_to_bson(id: &str) -> Bson {
    ObjectId::parse_str(id).map_or_else(|_| Bson::String(id.to_string()), Bson::ObjectId)
}

pub fn to_document<T: Serialize>(item: &T) -> Result<Document, DbError> {
    let mut document =
        bson::to_document(item).map_err(|e| DbError::Serialization(e.to_string()))?;
    match document.get("_id") {
        Some(Bson::Null) => {
            document.remove("_id");
        }
        Some(Bson::String(id)) => {
            let id = id_to_bson(id);
            document.insert("_id", id);
        }
        _ => {}
    }
    Ok(document)
}

pub fn from_document<T: DeserializeOwned>(mut document: Document) -> Result<T, DbError> {
    if let Ok(id) = document.get_object_id("_id") {
        document.insert("_id", id.to_hex());
    }
    bson::from_document(document).map_err(|e| DbError::Serialization(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mongodb::bson::doc;
    use serde::Deserialize;

    #[derive(Debug, Serialize, Deserialize)]
    struct Item<Id> {
        #[serde(rename = "_id")]
        id: Option<Id>,
    }

    #[test]
    fn ids_are_object_ids_in_mongo_and_strings_in_models() {
        let id = ObjectId::new();
        let item: Item<String> = from_document(doc! { "_id": id }).unwrap();
        assert_eq!(item.id, Some(id.to_hex()));
        assert_eq!(to_document(&item).unwrap(), doc! { "_id": id });

        let native: Item<ObjectId> = from_document(doc! { "_id": id }).unwrap();
        assert_eq!(native.id, Some(id));

        let new = Item::<String> { id: None };
        assert_eq!(to_document(&new).unwrap(), doc! {});
        assert_eq!(id_to_bson("slug"), Bson::String("slug".into()));
    }
}
