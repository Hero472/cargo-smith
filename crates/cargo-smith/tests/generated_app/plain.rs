use serde_json::{Value, json};

use crate::server::Server;

pub fn check(app: &Server) {
    assert_eq!(app.call("GET", "/health", "", Value::Null).0, 200);
    app.check_crud("/users", "");

    let product = json!({
        "title": "pen", "price": 1.5, "stock": 3, "active": true, "sold": 5_000_000_000_i64,
        "size": 4_000_000_000_u32, "notes": "blue",
    });
    let (status, body) = app.call("POST", "/products", "", product.clone());
    assert_eq!(status, 201, "{body}");
    let path = format!("/products/{}", body["data"]["_id"].as_str().unwrap());

    // Unsent fields stay, `null` clears optional ones.
    let change = json!({ "price": 2.5, "notes": null, "rating": 4.5 });
    assert_eq!(app.call("PUT", &path, "", change).0, 200);
    let mut expected = product.clone();
    expected["_id"] = body["data"]["_id"].clone();
    expected["price"] = json!(2.5);
    expected["notes"] = Value::Null;
    expected["rating"] = json!(4.5);
    let (_, body) = app.call("GET", &path, "", Value::Null);
    assert_eq!(body["data"], expected);

    for (field, bad) in [
        ("title", json!("")),
        ("price", json!("x")),
        ("stock", Value::Null),
    ] {
        let mut invalid = product.clone();
        invalid[field] = bad;
        assert_eq!(app.call("POST", "/products", "", invalid).0, 400, "{field}");
    }
}
