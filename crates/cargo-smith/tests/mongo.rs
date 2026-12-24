//! Repository tests against a real server. Run like `generated_app.rs`.

use std::time::{Duration, SystemTime};

use cargo_smith::smith_auth::{NewUser, Session, SessionStore, StoreError, UserChange, UserStore};
use cargo_smith::smith_auth::{Purpose, Verification, VerificationStore};
use cargo_smith::{
    Db, MongoSessions, MongoUsers, MongoVerifications, PaginationQuery, QueryFields, Repository,
};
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

#[actix_web::test]
#[ignore = "needs MONGODB_URL"]
async fn stores_users_and_logins() {
    let url = std::env::var("MONGODB_URL").expect("set MONGODB_URL to run this test");
    let db = Db::connect(&url, &format!("smith_auth_{}", std::process::id()))
        .await
        .unwrap();
    let users = MongoUsers::new(&db).await.unwrap();
    MongoUsers::new(&db).await.expect("restarting works");
    let new_user = |username: &str, email: Option<&str>| NewUser {
        username: username.into(),
        email: email.map(Into::into),
        email_verified_at: None,
        password_hash: Some("old".into()),
        role: "user".into(),
    };
    let user = users.create(new_user("ana", Some("ana@x.test"))).await;
    let user = user.unwrap();
    assert!(matches!(
        users.create(new_user("ana", None)).await,
        Err(StoreError::DuplicateUsername)
    ));
    assert!(matches!(
        users.create(new_user("eva", Some("ana@x.test"))).await,
        Err(StoreError::DuplicateEmail)
    ));
    // Several users without an email are fine.
    let bob = users.create(new_user("bob", None)).await.unwrap();
    users.create(new_user("eva", None)).await.unwrap();

    let find = async || users.find_by_id(&user.id).await.unwrap().unwrap();
    let now = SystemTime::now();
    let changes = [
        UserChange::Password("new".into()),
        UserChange::Role("admin".into()),
        UserChange::Email {
            address: "ana@y.test".into(),
            verified_at: Some(now),
        },
        UserChange::Block {
            at: now,
            until: Some(now + Duration::from_secs(60)),
            reason: Some("spam".into()),
        },
    ];
    for change in changes {
        assert!(users.update(&user.id, change).await.unwrap());
    }
    let found = find().await;
    assert_eq!(found.password_hash.as_deref(), Some("new"));
    assert_eq!(found.role, "admin");
    assert!(found.email_verified_at.is_some() && found.blocked_at.is_some());
    assert_eq!(found.blocked_reason.as_deref(), Some("spam"));
    assert!(found.is_blocked());
    assert!(found.updated_at >= found.created_at);
    users.update(&user.id, UserChange::Unblock).await.unwrap();
    let found = find().await;
    assert!(found.blocked_at.is_none() && found.blocked_until.is_none());
    let verify = |address: &str| UserChange::VerifyEmail {
        address: address.into(),
        at: now,
    };
    let old_email = users.update(&user.id, verify("ana@x.test")).await;
    assert!(!old_email.unwrap());
    let current_email = users.update(&user.id, verify("ana@y.test")).await;
    assert!(current_email.unwrap());

    let taken = UserChange::Email {
        address: "ana@y.test".into(),
        verified_at: None,
    };
    assert!(matches!(
        users.update(&bob.id, taken).await,
        Err(StoreError::DuplicateEmail)
    ));
    assert!(users.find_by_username("ana").await.unwrap().is_some());
    assert!(users.find_by_email("ana@y.test").await.unwrap().is_some());
    assert!(users.find_by_id("not-an-id").await.unwrap().is_none());
    assert!(users.delete(&bob.id).await.unwrap());
    assert!(!users.delete(&bob.id).await.unwrap());

    let sessions = MongoSessions::new(&db).await.unwrap();
    let now = SystemTime::now();
    let later = now + Duration::from_secs(60);
    let session = |id: &str, expires_at| Session {
        id: id.into(),
        user_id: user.id.clone(),
        refresh_id: Some("a".into()),
        previous_refresh_id: None,
        rotated_at: None,
        expires_at,
    };
    sessions.create(session("live", later)).await.unwrap();
    let old = now - Duration::from_secs(1);
    sessions.create(session("expired", old)).await.unwrap();
    assert!(!sessions.rotate("expired", "a", "b", later).await.unwrap());

    // Only one of several simultaneous refreshes may win.
    let attempts = (0..10).map(|_| sessions.rotate("live", "a", "b", later));
    let results = futures::future::join_all(attempts).await;
    assert_eq!(
        results.into_iter().filter(|r| *r.as_ref().unwrap()).count(),
        1
    );
    let live = sessions.find("live").await.unwrap().unwrap();
    assert_eq!(live.refresh_id.as_deref(), Some("b"));
    assert_eq!(live.previous_refresh_id.as_deref(), Some("a"));
    assert!(live.rotated_at.is_some());

    sessions.delete_for_user(&user.id).await.unwrap();
    assert!(sessions.find("live").await.unwrap().is_none());
    db.client.database(&db.db_name).drop().await.unwrap();
}

#[actix_web::test]
#[ignore = "needs MONGODB_URL"]
async fn stores_verifications() {
    let url = std::env::var("MONGODB_URL").expect("set MONGODB_URL to run this test");
    let db = Db::connect(&url, &format!("smith_verify_{}", std::process::id()))
        .await
        .unwrap();
    let store = MongoVerifications::new(&db).await.unwrap();
    let now = SystemTime::now();
    let verification = |user: &str, token: &str| Verification {
        user_id: user.into(),
        purpose: Purpose::VerifyEmail,
        email: format!("{user}@x.test"),
        token_hash: token.into(),
        code_hash: "code".into(),
        code_attempts: 0,
        sent_at: now,
        expires_at: now + Duration::from_secs(60),
    };
    store.create(verification("ana", "old")).await.unwrap();
    store.create(verification("ana", "new")).await.unwrap();
    store.create(verification("bob", "bob")).await.unwrap();
    let duplicate = store.create(verification("eva", "new")).await;
    assert!(duplicate.is_err());
    assert!(store.find_by_token("old").await.unwrap().is_some());
    let find = async |email| store.find_by_email(email, Purpose::VerifyEmail).await;
    assert_eq!(find("ana@x.test").await.unwrap().len(), 2);
    assert!(find("other@x.test").await.unwrap().is_empty());

    // Neither simultaneous guesses nor simultaneous uses get around the limits.
    let guesses = (0..10).map(|_| store.count_attempt("new", 3));
    let guesses = futures::future::join_all(guesses).await;
    assert_eq!(guesses.iter().filter(|r| *r.as_ref().unwrap()).count(), 3);
    let uses = futures::future::join_all((0..10).map(|_| store.take("new"))).await;
    assert_eq!(uses.iter().filter(|r| *r.as_ref().unwrap()).count(), 1);

    store.delete_for_user("bob").await.unwrap();
    assert!(store.find_by_token("bob").await.unwrap().is_none());
    db.client.database(&db.db_name).drop().await.unwrap();
}
