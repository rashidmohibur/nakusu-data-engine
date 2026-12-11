use crate::{db_models::crud::CrudRepository, help::err::AppErr};
pub use nakusu_common::{TaxRateType, Upsider};
use sqlx::{MySql, MySqlPool, mysql::MySqlArguments, query::Query};

#[macro_export]
macro_rules! upsider_table {
    () => {
        "tbl_upsider"
    };
}

macro_rules! with_upsider_csv_columns {
    ($query:ident) => {
        $query!(
            transaction_date,
            merchant,
            settlement_id,
            url,
            withdrawal_amount,
            deposit_amount,
            currency,
            foreign_currency_amount,
            exchange_rate,
            card_name,
            group_name,
            cardholder_name,
            debit_account,
            debit_tax_class,
            credit_account,
            credit_tax_class,
            application_id,
            application_status,
            memo,
            remarks,
            receipt_count,
            foreign_fee_incl_tax,
            foreign_fee_tax_rate,
            registered_business_name,
            registration_number,
            registration_check_result
        )
    };
}

macro_rules! upsider_assignments {
    ($($column:ident),+) => {
        concat!(
            "project_id = ?, row_index = ?, ",
            $(stringify!($column), " = ?, ",)+
            "receipt_file_names = ?",
        )
    };
}

macro_rules! upsider_import_query {
    ($first:ident $(, $column:ident)+) => {
        concat!(
            "INSERT INTO ", upsider_table!(),
            " SET project_id = ?, row_index = ?, ",
            stringify!($first), " = ?, ",
            $(stringify!($column), " = ?, ",)+
            "receipt_file_names = ? AS incoming ON DUPLICATE KEY UPDATE ",
            // Compare before assigning the incoming columns. JSON comparison is
            // NULL-safe and detects text changes even under a case-insensitive collation.
            "process_status = CASE WHEN ", upsider_table!(), ".process_status = 'PROCESSED' AND ",
            "JSON_ARRAY(", upsider_table!(), ".", stringify!($first),
            $(", ", upsider_table!(), ".", stringify!($column),)+
            ") <> JSON_ARRAY(incoming.", stringify!($first),
            $(", incoming.", stringify!($column),)+
            ") THEN 'MODIFIED' ELSE ", upsider_table!(), ".process_status END, ",
            $(stringify!($column), " = incoming.", stringify!($column), ", ",)+
            stringify!($first), " = incoming.", stringify!($first), ", ",
            "row_index = incoming.row_index",
        )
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

impl<'a> UpsiderRepo<'a> {
    pub fn new(pool: &'a MySqlPool) -> Self {
        Self { pool }
    }

    /// Upsert CSV data within its project, leaving receipts, locks and deletion flags intact.
    pub async fn import_rows(&self, rows: &[Upsider]) -> Result<(), AppErr> {
        let mut transaction = self.pool.begin().await?;
        for row in rows {
            let query = sqlx::query(with_upsider_csv_columns!(upsider_import_query));
            bind_upsider_data(query, row)?
                .execute(&mut *transaction)
                .await?;
        }
        transaction.commit().await?;
        Ok(())
    }

    pub async fn update_images(&self, id: u64, file_names: &[String]) -> Result<u64, AppErr> {
        let file_names = serde_json::to_string(file_names)
            .map_err(|e| AppErr::new(format!("[SERIALIZE ERROR]: {e}")))?;

        // MySQL applies SET left to right, so process_status must come first
        // to compare against the old receipt_file_names.
        let result = sqlx::query(concat!(
            "UPDATE ",
            upsider_table!(),
            r#" SET
                process_status = CASE
                    WHEN process_status = 'PROCESSED'
                    THEN 'MODIFIED' ELSE process_status END,
                receipt_file_names = CAST(? AS JSON)
            WHERE upsider_id = ? AND is_deleted = FALSE"#
        ))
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
        let result = sqlx::query(concat!(
            "UPDATE ",
            upsider_table!(),
            " SET locked = ? WHERE upsider_id = ? AND is_deleted = FALSE",
        ))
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
            with_upsider_csv_columns!(upsider_assignments),
        ));
        let result = bind_upsider_data(query, u)?.execute(self.pool).await?;

        Ok(result.rows_affected())
    }

    async fn update(&self, u: &Upsider) -> Result<u64, AppErr> {
        let query = sqlx::query(concat!(
            "UPDATE ",
            upsider_table!(),
            " SET ",
            with_upsider_csv_columns!(upsider_assignments),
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
        let result = sqlx::query(concat!(
            "UPDATE ",
            upsider_table!(),
            " SET is_deleted = TRUE WHERE upsider_id = ? AND is_deleted = FALSE",
        ))
        .bind(id)
        .execute(self.pool)
        .await?;

        Ok(result.rows_affected())
    }
}
