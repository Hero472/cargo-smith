//! Repository tests against a real server. Run like `generated_app.rs`.

use cargo_smith::{Db, PaginationQuery, QueryFields, Repository};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Item {
    #[serde(rename = "_id", skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    name: String,
    rank: i64,
}

#[actix_web::test]
#[ignore = "needs MONGODB_URL"]
async fn paginates_filters_and_sorts() {
    let url = std::env::var("MONGODB_URL").expect("set MONGODB_URL to run this test");
    let db = Db::connect(&url, &format!("smith_repo_{}", std::process::id()))
        .await
        .unwrap();
    let repo = db.collection::<Item>("items");
    for rank in 1..=5 {
        let name = if rank == 5 { "a.b" } else { "axb" }.to_string();
        let item = Item {
            id: None,
            name,
            rank,
        };
        assert!(repo.create(&item).await.unwrap().id.is_some());
    }
    let fields = QueryFields {
        search: &["name"],
        filter: &["rank"],
        sort: &["rank"],
    };
    let find = async |query: &str| {
        let query = actix_web::web::Query::<PaginationQuery>::from_query(query).unwrap();
        let page = repo.find_paginated(&query, fields).await.unwrap();
        let ranks: Vec<i64> = page.items.iter().map(|item| item.rank).collect();
        (page.meta.total, ranks)
    };

    assert_eq!(
        find("page=2&limit=2&sort_by=rank&sort_order=asc").await,
        (5, vec![3, 4])
    );
    assert_eq!(find("rank=4").await, (1, vec![4]));
    assert_eq!(find("q=a.b").await, (1, vec![5]));
    assert_eq!(find("$where=false&limit=1").await.0, 5);
    assert_eq!(find("page=18446744073709551615").await, (5, vec![]));

    db.client.database(&db.db_name).drop().await.unwrap();
}
