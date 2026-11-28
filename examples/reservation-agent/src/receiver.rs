//! The stock receiver owns its ledger in a separate SQLite database.
use crate::Stock;
use ironweave::{ToolError, ToolOutput};
use serde_json::json;
use sqlx::{
    SqlitePool,
    sqlite::{SqliteConnectOptions, SqlitePoolOptions},
};
use std::path::Path;

pub struct Receiver(SqlitePool);

#[derive(Debug, PartialEq, Eq)]
pub struct Delivery {
    pub key: String,
    pub sku: String,
    pub quantity: i64,
}
#[derive(Debug, PartialEq, Eq)]
pub struct Reservation {
    pub delivery: Delivery,
    pub receipt: String,
}
#[derive(Debug, PartialEq, Eq)]
pub struct Ledger {
    pub attempts: Vec<Delivery>,
    pub reservations: Vec<Reservation>,
}

impl Receiver {
    pub async fn open(dir: &Path) -> Result<Self, sqlx::Error> {
        let pool = SqlitePoolOptions::new()
            .max_connections(2)
            .connect_with(
                SqliteConnectOptions::new()
                    .filename(dir.join("receiver.db"))
                    .create_if_missing(true),
            )
            .await?;
        sqlx::raw_sql("CREATE TABLE IF NOT EXISTS attempts (key TEXT NOT NULL, sku TEXT NOT NULL, quantity INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS reservations (key TEXT NOT NULL, sku TEXT NOT NULL, quantity INTEGER NOT NULL, receipt TEXT NOT NULL UNIQUE);")
            .execute(&pool).await?;
        Ok(Self(pool))
    }
    pub async fn audit(&self) -> Result<Ledger, sqlx::Error> {
        let mut tx = self.0.begin().await?;
        let attempts = sqlx::query_as::<_, (String, String, i64)>(
            "SELECT key, sku, quantity FROM attempts ORDER BY rowid",
        )
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .map(|(key, sku, quantity)| Delivery { key, sku, quantity })
        .collect();
        let reservations = sqlx::query_as::<_, (String, String, i64, String)>(
            "SELECT key, sku, quantity, receipt FROM reservations ORDER BY rowid",
        )
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .map(|(key, sku, quantity, receipt)| Reservation {
            delivery: Delivery { key, sku, quantity },
            receipt,
        })
        .collect();
        tx.commit().await?;
        Ok(Ledger {
            attempts,
            reservations,
        })
    }
    pub(crate) async fn reserve(
        &self,
        key: &str,
        stock: Stock,
        keyed: bool,
    ) -> Result<ToolOutput, ToolError> {
        let storage = |e: sqlx::Error| ToolError::Handler(e.to_string());
        let mut tx = self
            .0
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        sqlx::query("INSERT INTO attempts VALUES (?,?,?)")
            .bind(key)
            .bind(&stock.sku)
            .bind(stock.quantity)
            .execute(&mut *tx)
            .await
            .map_err(storage)?;
        let known = sqlx::query_as::<_, (String, i64, String)>(
            "SELECT sku,quantity,receipt FROM reservations WHERE key=? AND ?",
        )
        .bind(key)
        .bind(keyed)
        .fetch_optional(&mut *tx)
        .await
        .map_err(storage)?;
        const RESERVE: &str = "INSERT INTO reservations(key, sku, quantity, receipt)
             VALUES (?, ?, ?, lower(hex(randomblob(16)))) RETURNING receipt";
        let receipt = match known {
            Some((sku, quantity, receipt))
                if sku == stock.sku && quantity == i64::from(stock.quantity) =>
            {
                receipt
            }
            Some(_) => {
                tx.commit().await.map_err(storage)?;
                return Err(ToolError::Handler(
                    "operation key already binds different arguments".into(),
                ));
            }
            None => sqlx::query_scalar::<_, String>(RESERVE)
                .bind(key)
                .bind(&stock.sku)
                .bind(stock.quantity)
                .fetch_one(&mut *tx)
                .await
                .map_err(storage)?,
        };
        tx.commit().await.map_err(storage)?;
        let mut output = ToolOutput::new(receipt);
        output
            .updates
            .insert("reserved_quantity".into(), json!(stock.quantity));
        Ok(output)
    }
}
