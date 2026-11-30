use serde::{Deserialize, Serialize};
use sqlx::{mysql::MySqlArguments, query::Query, FromRow, MySql, MySqlPool};
use crate::{help::err::AppErr, db_models::crud::CrudRepository, models::tax_rate_type::TaxRateType};

#[macro_export]
macro_rules! upsider_table {
    () => {
        "tbl_upsider"
    };
}

/// Processing state of an Upsider row, stored in `upsider.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ProcessStatus {
    /// Never processed (or processed before but not yet written back).
    #[default]
    Unprocessed,
    /// Processed by the batch pipeline (or applied from 個別実行).
    Processed,
    /// Was PROCESSED, then its data or images changed. Needs re-processing.
    Modified,
}

impl ProcessStatus {
    /// Value stored in the `process_status` column.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unprocessed => "UNPROCESSED",
            Self::Processed => "PROCESSED",
            Self::Modified => "MODIFIED",
        }
    }
}

impl TryFrom<String> for ProcessStatus {
    type Error = AppErr;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        [Self::Unprocessed, Self::Processed, Self::Modified]
            .into_iter()
            .find(|status| status.as_str() == value)
            .ok_or_else(|| AppErr::new(format!("Invalid Upsider process status: {value:?}")))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct Upsider {
    #[sqlx(try_from = "u64")]
    pub upsider_id: usize,
    pub project_id: i32,
    #[sqlx(try_from = "u32")]
    pub row_index: usize,
    pub transaction_date: String,
    pub merchant: String,
    pub settlement_id: String,
    pub url: String,
    pub withdrawal_amount: Option<i32>,
    pub deposit_amount: Option<i32>,
    pub currency: String,
    pub foreign_currency_amount: Option<f64>,
    pub exchange_rate: Option<f64>,
    pub card_name: String,
    pub group_name: String,
    pub cardholder_name: String,
    pub debit_account: String,
    pub debit_tax_class: String,
    pub credit_account: String,
    pub credit_tax_class: String,
    pub application_id: String,
    pub application_status: String,
    pub memo: String,
    pub remarks: String,
    pub receipt_count: Option<i32>,
    pub foreign_fee_incl_tax: Option<f64>,
    pub foreign_fee_tax_rate: Option<TaxRateType>,
    pub registered_business_name: Option<String>,
    pub registration_number: Option<String>,
    pub registration_check_result: Option<bool>,
    #[sqlx(json)]
    pub receipt_file_names: Vec<String>,
    #[sqlx(rename = "process_status", try_from = "String")]
    pub status: ProcessStatus,
    pub locked: bool,
    pub is_deleted: bool,
}

macro_rules! upsider_data_assignments {
    () => {
        "project_id = ?, row_index = ?, transaction_date = ?, merchant = ?,
        settlement_id = ?, url = ?, withdrawal_amount = ?, deposit_amount = ?,
        currency = ?, foreign_currency_amount = ?, exchange_rate = ?,
        card_name = ?, group_name = ?, cardholder_name = ?,
        debit_account = ?, debit_tax_class = ?, credit_account = ?, credit_tax_class = ?,
        application_id = ?, application_status = ?, memo = ?, remarks = ?,
        receipt_count = ?, foreign_fee_incl_tax = ?, foreign_fee_tax_rate = ?,
        registered_business_name = ?, registration_number = ?, registration_check_result = ?,
        receipt_file_names = ?"
    };
}

fn bind_upsider_data<'q>(
    query: Query<'q, MySql, MySqlArguments>,
    u: &'q Upsider,
) -> Result<Query<'q, MySql, MySqlArguments>, AppErr> {
    let receipt_file_names = serde_json::to_string(&u.receipt_file_names)
        .map_err(|e| AppErr::new(format!("[SERIALIZE ERROR]: {e}")))?;

    Ok(query
        .bind(u.project_id)
        .bind(u.row_index as u64)
        .bind(&u.transaction_date)
        .bind(&u.merchant)
        .bind(&u.settlement_id)
        .bind(&u.url)
        .bind(u.withdrawal_amount)
        .bind(u.deposit_amount)
        .bind(&u.currency)
        .bind(u.foreign_currency_amount)
        .bind(u.exchange_rate)
        .bind(&u.card_name)
        .bind(&u.group_name)
        .bind(&u.cardholder_name)
        .bind(&u.debit_account)
        .bind(&u.debit_tax_class)
        .bind(&u.credit_account)
        .bind(&u.credit_tax_class)
        .bind(&u.application_id)
        .bind(&u.application_status)
        .bind(&u.memo)
        .bind(&u.remarks)
        .bind(u.receipt_count)
        .bind(u.foreign_fee_incl_tax)
        .bind(u.foreign_fee_tax_rate.as_ref().map(TaxRateType::as_str))
        .bind(&u.registered_business_name)
        .bind(&u.registration_number)
        .bind(&u.registration_check_result)
        .bind(receipt_file_names))
}

pub struct UpsiderRepo<'a> {
    pool: &'a MySqlPool,
}

impl <'a> UpsiderRepo<'a> {
    pub fn new(pool: &'a MySqlPool) -> Self {
        Self { pool }
    }

    pub async fn update_images(&self, id: u64, file_names: &[String]) -> Result<u64, AppErr> {
        let file_names = serde_json::to_string(file_names)
            .map_err(|e| AppErr::new(format!("[SERIALIZE ERROR]: {e}")))?;

        // MySQL applies SET left to right, so process_status must come first
        // to compare against the old receipt_file_names.
        let result = sqlx::query(
            concat!("UPDATE ", upsider_table!(), r#" SET
                process_status = CASE
                    WHEN process_status = 'PROCESSED'
                    THEN 'MODIFIED' ELSE process_status END,
                receipt_file_names = CAST(? AS JSON)
            WHERE upsider_id = ? AND is_deleted = FALSE"#),
        )
        .bind(&file_names)
        .bind(&file_names)
        .bind(id)
        .execute(self.pool)
        .await?;

        Ok(result.rows_affected())
    }

    /// Sets or clears the lock. Does not touch process_status.
    /// Returns the number of rows matched (0 if missing or deleted).
    pub async fn set_lock_status(&self, id: u64, locked: bool) -> Result<u64, AppErr> {
        let result = sqlx::query(
            concat!(
                "UPDATE ",
                upsider_table!(),
                " SET locked = ? WHERE upsider_id = ? AND is_deleted = FALSE",
            ),
        )
        .bind(locked)
        .bind(id)
        .execute(self.pool)
        .await?;

        Ok(result.rows_affected())
    }
}

const FETCH_UPSIDER_BY_ID: &str = concat!(
    "SELECT * FROM ",
    upsider_table!(),
    " WHERE upsider_id = ? AND is_deleted = FALSE",
);

impl CrudRepository for UpsiderRepo<'_> {
    type Entity = Upsider;
    type Id = u64;

    async fn fetch_one(&self, id: u64) -> Result<Upsider, AppErr> {
        Ok(sqlx::query_as(FETCH_UPSIDER_BY_ID)
            .bind(id)
            .fetch_one(self.pool)
            .await?)
    }

    async fn fetch_optional(&self, id: u64) -> Result<Option<Upsider>, AppErr> {
        Ok(sqlx::query_as(FETCH_UPSIDER_BY_ID)
            .bind(id)
            .fetch_optional(self.pool)
            .await?)
    }

    async fn fetch_all(&self) -> Result<Vec<Upsider>, AppErr> {
        Ok(sqlx::query_as(concat!(
            "SELECT * FROM ",
            upsider_table!(),
            " WHERE is_deleted = FALSE ORDER BY upsider_id",
        ))
        .fetch_all(self.pool)
        .await?)
    }

    /// Lets the database generate the ID and initialize the status, lock, and deletion flag.
    async fn insert(&self, u: &Upsider) -> Result<u64, AppErr> {
        let query = sqlx::query(concat!(
            "INSERT INTO ",
            upsider_table!(),
            " SET ",
            upsider_data_assignments!(),
        ));
        let result = bind_upsider_data(query, u)?.execute(self.pool).await?;

        Ok(result.rows_affected())
    }

    async fn update(&self, u: &Upsider) -> Result<u64, AppErr> {
        let query = sqlx::query(concat!(
            "UPDATE ",
            upsider_table!(),
            " SET ",
            upsider_data_assignments!(),
            ",
            process_status = CASE WHEN process_status = 'PROCESSED' THEN 'MODIFIED' ELSE process_status END
            WHERE upsider_id = ? AND is_deleted = FALSE",
        ));
        let result = bind_upsider_data(query, u)?
            .bind(u.upsider_id as u64)
            .execute(self.pool)
            .await?;

        Ok(result.rows_affected())
    }

    async fn delete(&self, id: u64) -> Result<u64, AppErr> {
        let result = sqlx::query(
            concat!(
                "UPDATE ",
                upsider_table!(),
                " SET is_deleted = TRUE WHERE upsider_id = ? AND is_deleted = FALSE",
            ),
        )
        .bind(id)
        .execute(self.pool)
        .await?;

        Ok(result.rows_affected())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use sqlx::mysql::MySqlPoolOptions;

    pub(crate) fn sample(id: u64) -> Upsider {
        Upsider {
            upsider_id: id as usize,
            project_id: 1,
            row_index: 1,
            transaction_date: "2026-11-30".into(),
            merchant: "updated".into(),
            settlement_id: String::new(),
            url: String::new(),
            withdrawal_amount: Some(100),
            deposit_amount: None,
            currency: "JPY".into(),
            foreign_currency_amount: None,
            exchange_rate: None,
            card_name: String::new(),
            group_name: String::new(),
            cardholder_name: String::new(),
            debit_account: String::new(),
            debit_tax_class: String::new(),
            credit_account: String::new(),
            credit_tax_class: String::new(),
            application_id: String::new(),
            application_status: String::new(),
            memo: String::new(),
            remarks: String::new(),
            receipt_count: Some(2),
            foreign_fee_incl_tax: None,
            foreign_fee_tax_rate: None,
            registered_business_name: None,
            registration_number: None,
            registration_check_result: Some(true),
            receipt_file_names: vec!["a.png".into()],
            status: ProcessStatus::Processed,
            locked: false,
            is_deleted: false,
        }
    }

    /// Requires a MySQL with `sql/ds.sql` applied:
    /// `TEST_DB_URL=mysql://... cargo test -- --ignored`
    #[tokio::test]
    #[ignore]
    async fn crud_round_trip_hides_soft_deleted_rows() {
        // LAST_INSERT_ID() is connection-local.
        let pool = MySqlPoolOptions::new()
            .max_connections(1)
            .connect(&std::env::var("TEST_DB_URL").unwrap())
            .await
            .unwrap();
        let repo = UpsiderRepo::new(&pool);
        let mut entity = sample(0);
        entity.merchant = "O'Brien Market".into();
        entity.locked = true;
        entity.is_deleted = true;

        assert_eq!(repo.insert(&entity).await.unwrap(), 1);
        let id: u64 = sqlx::query_scalar("SELECT LAST_INSERT_ID()")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_ne!(id, 0);
        let row = repo.fetch_one(id).await.unwrap();
        assert_eq!(row.upsider_id, usize::try_from(id).unwrap());
        assert_eq!(row.row_index, entity.row_index);
        assert_eq!(row.merchant, entity.merchant);
        assert_eq!(row.withdrawal_amount, entity.withdrawal_amount);
        assert_eq!(row.deposit_amount, entity.deposit_amount);
        assert_eq!(row.receipt_file_names, entity.receipt_file_names);
        assert_eq!(row.receipt_count, entity.receipt_count);
        assert_eq!(row.registration_check_result, entity.registration_check_result);
        assert_eq!(row.status, ProcessStatus::Unprocessed);
        assert!(!row.locked);
        assert!(!row.is_deleted);
        assert!(repo.fetch_all().await.unwrap().iter().any(|r| r.upsider_id == row.upsider_id));

        let updated = sample(id);
        assert_eq!(repo.update(&updated).await.unwrap(), 1);
        let found = repo.fetch_optional(id).await.unwrap().unwrap();
        assert_eq!(found.merchant, updated.merchant);

        assert_eq!(repo.delete(id).await.unwrap(), 1);
        assert_eq!(repo.delete(id).await.unwrap(), 0, "already deleted");
        assert_eq!(repo.update(&updated).await.unwrap(), 0, "deleted rows are not updated");
        assert_eq!(
            repo.fetch_one(id).await.unwrap_err().to_string(),
            AppErr::from(sqlx::Error::RowNotFound).to_string(),
        );
        assert!(repo.fetch_optional(id).await.unwrap().is_none());
        assert!(!repo.fetch_all().await.unwrap().iter().any(|r| r.upsider_id == row.upsider_id));

        let (deleted,): (bool,) = sqlx::query_as(concat!(
            "SELECT is_deleted FROM ",
            upsider_table!(),
            " WHERE upsider_id = ?",
        ))
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert!(deleted, "row still exists, only flagged");
    }

    async fn status_and_lock(pool: &MySqlPool, id: u64) -> (String, bool) {
        sqlx::query_as(concat!(
            "SELECT CAST(process_status AS CHAR), locked FROM ",
            upsider_table!(),
            " WHERE upsider_id = ?",
        ))
            .bind(id)
            .fetch_one(pool)
            .await
            .unwrap()
    }

    /// Requires a MySQL with `sql/ds.sql` applied:
    /// `TEST_DB_URL=mysql://... cargo test -- --ignored`
    #[tokio::test]
    #[ignore]
    async fn overwrite_images_and_lock_status_rules() {
        let pool = MySqlPool::connect(&std::env::var("TEST_DB_URL").unwrap()).await.unwrap();
        let repo = UpsiderRepo::new(&pool);
        let imgs = |names: &[&str]| names.iter().map(|s| s.to_string()).collect::<Vec<_>>();

        let id = sqlx::query(concat!(
            "INSERT INTO ",
            upsider_table!(),
            " (project_id, row_index, process_status, receipt_file_names) \
             VALUES (1, 1, 'PROCESSED', JSON_ARRAY('a.png'))",
        ))
        .execute(&pool)
        .await
        .unwrap()
        .last_insert_id();

        assert_eq!(repo.update_images(id, &imgs(&["a.png"])).await.unwrap(), 1);
        assert_eq!(status_and_lock(&pool, id).await.0, "PROCESSED", "same images keep PROCESSED");

        assert_eq!(repo.set_lock_status(id, true).await.unwrap(), 1);
        assert_eq!(status_and_lock(&pool, id).await, ("PROCESSED".into(), true), "lock keeps status");

        assert_eq!(repo.update_images(id, &imgs(&["a.png", "b.png"])).await.unwrap(), 1);
        assert_eq!(status_and_lock(&pool, id).await.0, "MODIFIED");

        sqlx::query(concat!(
            "UPDATE ",
            upsider_table!(),
            " SET process_status = 'UNPROCESSED' WHERE upsider_id = ?",
        ))
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
        repo.update_images(id, &imgs(&["c.png"])).await.unwrap();
        assert_eq!(status_and_lock(&pool, id).await.0, "UNPROCESSED");

        assert_eq!(repo.set_lock_status(id, false).await.unwrap(), 1);
        assert_eq!(status_and_lock(&pool, id).await, ("UNPROCESSED".into(), false));

        repo.delete(id).await.unwrap();
        assert_eq!(repo.update_images(id, &imgs(&["d.png"])).await.unwrap(), 0);
        assert_eq!(repo.set_lock_status(id, true).await.unwrap(), 0);
    }
}
