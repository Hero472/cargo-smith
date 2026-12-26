//! Turso, through its [HTTP API](https://docs.turso.tech/sdk/http/reference).

use std::time::Duration;

use reqwest::Client;
use reqwest::redirect::Policy;
use serde::Deserialize;
use serde_json::{Value as Json, json};

use super::database::store_error;
use super::values::{Row, Value, unexpected};
use crate::stores::StoreError;

const TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone)]
pub struct Turso {
    http: Client,
    address: String,
    token: String,
}

#[derive(Deserialize)]
struct Answer {
    results: Vec<Outcome>,
}

/// Of one request in the list.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Outcome {
    Ok { response: Response },
    Error { error: Failure },
}

#[derive(Deserialize)]
struct Response {
    /// Closing has none.
    result: Option<Done>,
}

#[derive(Deserialize)]
struct Failure {
    message: String,
}

#[derive(Deserialize)]
struct Done {
    rows: Vec<Vec<Cell>>,
    affected_row_count: u64,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Cell {
    Null,
    Text {
        value: String,
    },
    /// A string, because JavaScript would round large numbers.
    Integer {
        value: String,
    },
}

impl Turso {
    /// Takes the address that Turso shows, which starts with `libsql://` or `turso://`.
    pub fn new(url: &str, token: &str) -> Result<Self, StoreError> {
        let url = url.trim_end_matches('/');
        let host = url
            .strip_prefix("libsql://")
            .or_else(|| url.strip_prefix("turso://"));
        let url = host.map_or(url.to_string(), |host| format!("https://{host}"));
        let http = Client::builder().timeout(TIMEOUT).redirect(Policy::none());
        Ok(Self {
            http: http.build().map_err(store_error)?,
            address: format!("{url}/v2/pipeline"),
            token: token.to_string(),
        })
    }

    pub async fn execute(&self, sql: &str, params: Vec<Value>) -> Result<u64, StoreError> {
        Ok(self.run_one(sql, params).await?.affected_row_count)
    }

    pub async fn query(&self, sql: &str, params: Vec<Value>) -> Result<Vec<Row>, StoreError> {
        let rows = self.run_one(sql, params).await?.rows.into_iter();
        rows.map(|row| {
            let values: Result<_, _> = row.into_iter().map(read).collect();
            values.map(Row::new)
        })
        .collect()
    }

    /// Runs several statements, which must not contain a `;` themselves.
    pub async fn execute_script(&self, script: &str) -> Result<(), StoreError> {
        let statements = script.split(';').map(str::trim).filter(|s| !s.is_empty());
        self.run(statements.map(|sql| (sql, vec![])).collect())
            .await?;
        Ok(())
    }

    async fn run_one(&self, sql: &str, params: Vec<Value>) -> Result<Done, StoreError> {
        let done = self.run(vec![(sql, params)]).await?;
        done.into_iter().next().ok_or_else(unexpected)
    }

    /// Runs statements in one trip over the network.
    async fn run(&self, statements: Vec<(&str, Vec<Value>)>) -> Result<Vec<Done>, StoreError> {
        let count = statements.len();
        let execute = |(sql, params): (&str, Vec<Value>)| {
            let args: Vec<Json> = params.into_iter().map(write).collect();
            json!({ "type": "execute", "stmt": { "sql": sql, "args": args } })
        };
        let mut requests: Vec<Json> = statements.into_iter().map(execute).collect();
        // Or the server would keep the connection open for more.
        requests.push(json!({ "type": "close" }));

        let request = self.http.post(&self.address).bearer_auth(&self.token);
        let request = request.json(&json!({ "requests": requests }));
        let response = request.send().await.map_err(store_error)?;
        let status = response.status();
        if !status.is_success() {
            return Err(StoreError::Other(format!("Turso answered {status}")));
        }
        let answer: Answer = response.json().await.map_err(store_error)?;
        let results = answer.results.into_iter().take(count);
        let done: Vec<Done> = results
            .map(|outcome| match outcome {
                Outcome::Ok { response } => response.result.ok_or_else(unexpected),
                Outcome::Error { error } => Err(store_error(error.message)),
            })
            .collect::<Result<_, _>>()?;
        if done.len() == count {
            Ok(done)
        } else {
            Err(unexpected())
        }
    }
}

fn write(value: Value) -> Json {
    match value {
        Value::Text(Some(text)) => json!({ "type": "text", "value": text }),
        Value::Int(Some(number)) => json!({ "type": "integer", "value": number.to_string() }),
        Value::Text(None) | Value::Int(None) => json!({ "type": "null" }),
    }
}

fn read(cell: Cell) -> Result<Value, StoreError> {
    match cell {
        Cell::Null => Ok(Value::Text(None)),
        Cell::Text { value } => Ok(Value::Text(Some(value))),
        Cell::Integer { value } => {
            let number = value.parse().map_err(|_| unexpected())?;
            Ok(Value::Int(Some(number)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_address_that_turso_shows() {
        for (url, address) in [
            ("libsql://a-b.turso.io", "https://a-b.turso.io/v2/pipeline"),
            ("turso://a-b.turso.io/", "https://a-b.turso.io/v2/pipeline"),
            ("http://localhost:8080", "http://localhost:8080/v2/pipeline"),
        ] {
            assert_eq!(Turso::new(url, "token").unwrap().address, address);
        }
    }
}
