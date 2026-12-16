use crate::{
    help::{err::AppErr, upsider_receipts::plan_receipt_remap},
};
use nakusu_common::{project, upsider::UpsiderReceiptRemapResult};
pub use nakusu_common::{TaxRateType, Upsider};
use sqlx::{MySql, MySqlExecutor, MySqlPool, mysql::MySqlArguments, query::Query};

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

macro_rules! upsider_csv_assignments {
    ($($column:ident),+) => {
        concat!(
            "project_id = ?, row_index = ?",
            $(", ", stringify!($column), " = ?",)+
        )
    };
}

macro_rules! upsider_import_query {
    ($first:ident $(, $column:ident)+) => {
        concat!(
            "INSERT INTO ", upsider_table!(),
            " SET ", upsider_csv_assignments!($first $(, $column)+),
            " AS incoming ON DUPLICATE KEY UPDATE ",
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

fn bind_upsider_csv_data<'q>(
    query: Query<'q, MySql, MySqlArguments>,
    u: &'q Upsider,
) -> Query<'q, MySql, MySqlArguments> {
    query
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
}

pub(crate) fn encode_receipt_file_names(file_names: &[String]) -> Result<String, AppErr> {
    serde_json::to_string(file_names).map_err(|e| AppErr::new(format!("[SERIALIZE ERROR]: {e}")))
}

async fn write_receipt_file_names<'e>(
    executor: impl MySqlExecutor<'e>,
    id: u64,
    file_names: &[String],
) -> Result<u64, AppErr> {
    let file_names = encode_receipt_file_names(file_names)?;

    // MySQL applies SET left to right; compare the old receipt list first.
    let result = sqlx::query(concat!(
        "UPDATE ",
        upsider_table!(),
        r#" SET
            process_status = CASE
                WHEN process_status = 'PROCESSED' AND receipt_file_names <> CAST(? AS JSON)
                THEN 'MODIFIED' ELSE process_status END,
            receipt_file_names = CAST(? AS JSON)
        WHERE upsider_id = ? AND is_deleted = FALSE"#
    ))
    .bind(&file_names)
    .bind(&file_names)
    .bind(id)
    .execute(executor)
    .await?;
    Ok(result.rows_affected())
}

pub struct UpsiderRepo<'a> {
    pool: &'a MySqlPool,
}

impl<'a> UpsiderRepo<'a> {
    pub fn new(pool: &'a MySqlPool) -> Self {
        Self { pool }
    }

    /// Upsert CSV data only. New rows get default receipt lists; existing ones keep theirs.
    pub async fn import_rows(&self, rows: &[Upsider]) -> Result<(), AppErr> {
        let mut transaction = self.pool.begin().await?;
        for row in rows {
            let query = sqlx::query(with_upsider_csv_columns!(upsider_import_query));
            bind_upsider_csv_data(query, row)
                .execute(&mut *transaction)
                .await?;
        }
        transaction.commit().await?;
        Ok(())
    }

    pub async fn update_images(&self, id: u64, file_names: &[String]) -> Result<u64, AppErr> {
        write_receipt_file_names(self.pool, id, file_names).await
    }

    /// Rebuild receipt links in one transaction, leaving unchanged rows untouched.
    pub async fn remap_receipts(
        &self,
        project_id: i32,
        file_names: Vec<String>,
    ) -> Result<UpsiderReceiptRemapResult, AppErr> {
        let mut transaction = self.pool.begin().await?;
        let rows = sqlx::query_as(concat!(
            "SELECT * FROM ",
            upsider_table!(),
            " WHERE project_id = ? AND is_deleted = FALSE",
            " ORDER BY row_index, upsider_id FOR UPDATE"
        ))
        .bind(project_id)
        .fetch_all(&mut *transaction)
        .await?;
        let result = plan_receipt_remap(project_id, &rows, file_names);
        for change in &result.changes {
            write_receipt_file_names(
                &mut *transaction,
                change.upsider_id as u64,
                &change.receipt_file_names,
            )
            .await?;
        }
        transaction.commit().await?;
        Ok(result)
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

    async fn fetch_one(&self, id: u64) -> Result<Upsider, AppErr> {
        Ok(sqlx::query_as(concat!( "SELECT * FROM ", upsider_table!(), " WHERE upsider_id = ? AND is_deleted = FALSE",))
            .bind(id)
            .fetch_one(self.pool)
            .await?)
    }

    pub async fn fetch_by_project_id(&self, project_id: i32) -> Result<Vec<Upsider>, AppErr> {
        Ok(sqlx::query_as(concat!( "SELECT * FROM ", upsider_table!(), " WHERE project_id = ? AND is_deleted = FALSE",))
            .bind(project_id)
            .fetch_all(self.pool)
            .await?)
    }

    async fn fetch_optional(&self, id: u64) -> Result<Option<Upsider>, AppErr> {
        Ok(sqlx::query_as(concat!("SELECT * FROM ", upsider_table!(), " WHERE upsider_id = ? AND is_deleted = FALSE",))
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
            with_upsider_csv_columns!(upsider_csv_assignments),
            ", receipt_file_names = ?",
        ));
        let result = bind_upsider_csv_data(query, u)
            .bind(encode_receipt_file_names(&u.receipt_file_names)?)
            .execute(self.pool)
            .await?;

        Ok(result.rows_affected())
    }

    async fn update(&self, u: &Upsider) -> Result<u64, AppErr> {
        let query = sqlx::query(concat!(
            "UPDATE ",
            upsider_table!(),
            " SET ",
            with_upsider_csv_columns!(upsider_csv_assignments),
            ", receipt_file_names = ?,
            process_status = CASE WHEN process_status = 'PROCESSED' THEN 'MODIFIED' ELSE process_status END
            WHERE upsider_id = ? AND is_deleted = FALSE",
        ));
        let result = bind_upsider_csv_data(query, u)
            .bind(encode_receipt_file_names(&u.receipt_file_names)?)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::help::upsider_csv::parse_rows;
    use nakusu_common::ProcessStatus;
    use serde_json::json;

    /// Requires a test MySQL with `sql/ds.sql` applied and `TEST_DB_URL` set.
    #[tokio::test]
    #[ignore]
    async fn import_ignores_receipts_and_marks_only_csv_data_changes() {
        let pool = MySqlPool::connect(&std::env::var("TEST_DB_URL").unwrap())
            .await
            .unwrap();
        let project =
            sqlx::query("INSERT INTO tbl_project (project_directory) VALUES ('import-test')")
                .execute(&pool)
                .await
                .unwrap();
        let project_id = i32::try_from(project.last_insert_id()).unwrap();
        let fetch = || {
            sqlx::query_as::<_, Upsider>("SELECT * FROM tbl_upsider WHERE project_id = ?")
                .bind(project_id)
                .fetch_one(&pool)
        };

        let mut columns = [""; 26];
        columns[0] = "2026-11-01";
        columns[1] = "Example Shop";
        columns[2] = "import-test";
        let csv = format!("{}\n{}\n", ["header"; 26].join(","), columns.join(","));
        let mut rows = parse_rows(csv.as_bytes(), project_id).unwrap();
        rows[0].receipt_file_names = vec!["not-from-csv.pdf".into()];
        let repo = UpsiderRepo::new(&pool);

        repo.import_rows(&rows).await.unwrap();
        let inserted = fetch().await.unwrap();
        assert!(inserted.receipt_file_names.is_empty());
        assert_eq!(inserted.status, ProcessStatus::Unprocessed);

        sqlx::query(
            "UPDATE tbl_upsider SET receipt_file_names = JSON_ARRAY('kept.pdf'),
             locked = TRUE, process_status = 'PROCESSED' WHERE upsider_id = ?",
        )
        .bind(inserted.upsider_id as u64)
        .execute(&pool)
        .await
        .unwrap();

        rows[0].row_index += 1;
        repo.import_rows(&rows).await.unwrap();
        let unchanged = fetch().await.unwrap();
        assert_eq!(unchanged.row_index, rows[0].row_index);
        assert_eq!(unchanged.status, ProcessStatus::Processed);
        assert_eq!(unchanged.receipt_file_names, ["kept.pdf"]);
        assert!(unchanged.locked);

        rows[0].merchant.make_ascii_lowercase();
        repo.import_rows(&rows).await.unwrap();
        let changed = fetch().await.unwrap();
        assert_eq!(changed.upsider_id, inserted.upsider_id);
        assert_eq!(changed.merchant, "example shop");
        assert_eq!(changed.status, ProcessStatus::Modified);
        assert_eq!(changed.receipt_file_names, ["kept.pdf"]);
        assert!(changed.locked);
    }

    /// Requires a test MySQL with `sql/ds.sql` applied and `TEST_DB_URL` set.
    #[tokio::test]
    #[ignore]
    async fn remap_persists_only_changed_receipts_in_the_project() {
        let pool = MySqlPool::connect(&std::env::var("TEST_DB_URL").unwrap())
            .await
            .unwrap();
        let create_project = || {
            sqlx::query("INSERT INTO tbl_project (project_directory) VALUES ('remap-test')")
                .execute(&pool)
        };
        let project_id = i32::try_from(create_project().await.unwrap().last_insert_id()).unwrap();
        let other_id = i32::try_from(create_project().await.unwrap().last_insert_id()).unwrap();
        let old = "ガナ-テスト__2026-11-01-10-00-00__Shop__1500.pdf";
        let new = "カ\u{3099}ナ-テスト__2026-11-01-10-00-00__Shop__1500.pdf";
        let unchanged = "ガナ-テスト__2026-11-01-10-00-00__Shop__2000.pdf";
        sqlx::query(
            "INSERT INTO tbl_upsider
                (project_id, row_index, transaction_date, merchant, settlement_id, withdrawal_amount,
                 card_name, receipt_file_names, process_status, locked, is_deleted)
             VALUES
                (?, 1, '2026/11/01', 'Shop', 'changed', 1500, 'ガナ テスト', JSON_ARRAY(?), 'PROCESSED', TRUE, FALSE),
                (?, 2, '2026/11/01', 'Shop', 'unchanged', 2000, 'ガナ テスト', JSON_ARRAY(?), 'PROCESSED', FALSE, FALSE),
                (?, 3, '2026/11/01', 'Shop', 'stale', 3000, 'ガナ テスト', JSON_ARRAY('stale.pdf'), 'UNPROCESSED', FALSE, FALSE),
                (?, 4, '2026/11/01', 'Shop', 'deleted', 4000, 'ガナ テスト', JSON_ARRAY('deleted.pdf'), 'PROCESSED', FALSE, TRUE),
                (?, 1, '2026/11/01', 'Shop', 'other', 1500, 'ガナ テスト', JSON_ARRAY('other.pdf'), 'PROCESSED', FALSE, FALSE)",
        )
        .bind(project_id)
        .bind(old)
        .bind(project_id)
        .bind(unchanged)
        .bind(project_id)
        .bind(project_id)
        .bind(other_id)
        .execute(&pool)
        .await
        .unwrap();

        let repo = UpsiderRepo::new(&pool);
        let files = || vec![new.into(), unchanged.into(), "invalid.pdf".into()];
        let result = repo.remap_receipts(project_id, files()).await.unwrap();
        let rows = sqlx::query_as::<_, Upsider>(
            "SELECT * FROM tbl_upsider WHERE project_id IN (?, ?) ORDER BY project_id, row_index",
        )
        .bind(project_id)
        .bind(other_id)
        .fetch_all(&pool)
        .await
        .unwrap();

        assert_eq!(
            serde_json::to_value(result).unwrap(),
            json!({
                "projectId": project_id,
                "total": 3,
                "matched": 2,
                "changes": [
                    {"upsiderId": rows[0].upsider_id, "rowIndex": 1, "previousReceiptFileNames": [old],
                     "receiptFileNames": [new], "status": "MODIFIED"},
                    {"upsiderId": rows[2].upsider_id, "rowIndex": 3, "previousReceiptFileNames": ["stale.pdf"],
                     "receiptFileNames": [], "status": "UNPROCESSED"},
                ],
            })
        );
        assert_eq!(rows[0].receipt_file_names, [new]);
        assert_eq!(rows[0].status, ProcessStatus::Modified);
        assert!(rows[0].locked);
        assert_eq!(rows[1].receipt_file_names, [unchanged]);
        assert_eq!(rows[1].status, ProcessStatus::Processed);
        assert!(rows[2].receipt_file_names.is_empty());
        assert_eq!(rows[2].status, ProcessStatus::Unprocessed);
        assert_eq!(rows[3].receipt_file_names, ["deleted.pdf"]);
        assert_eq!(rows[4].receipt_file_names, ["other.pdf"]);
        assert!(
            repo.remap_receipts(project_id, files())
                .await
                .unwrap()
                .changes
                .is_empty()
        );
    }
}
