use nakusu_common::cash_file::CashFile;
use sqlx::{MySql, MySqlPool, Transaction};

use crate::help::err::AppErr;

macro_rules! select {
    () => {
        "SELECT cash_file_id, project_id, file_name, s3_key, file_size, content_type,
                upload_date, process_status, uploaded_by, remark
         FROM tbl_cash_file"
    };
}

/// Every query ignores soft-deleted rows; nothing here removes a row.
pub struct CashFileRepo<'a> {
    pool: &'a MySqlPool,
}

impl<'a> CashFileRepo<'a> {
    pub fn new(pool: &'a MySqlPool) -> Self {
        Self { pool }
    }

    pub async fn fetch_by_project(&self, project_id: i32) -> Result<Vec<CashFile>, AppErr> {
        Ok(sqlx::query_as(concat!(
            select!(),
            " WHERE project_id = ? AND is_deleted = FALSE ORDER BY file_name, cash_file_id"
        ))
        .bind(project_id)
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn fetch_one(&self, project_id: i32, cash_file_id: u64) -> Result<Option<CashFile>, AppErr> {
        Ok(sqlx::query_as(concat!(
            select!(),
            " WHERE cash_file_id = ? AND project_id = ? AND is_deleted = FALSE"
        ))
        .bind(cash_file_id)
        .bind(project_id)
        .fetch_optional(self.pool)
        .await?)
    }

    pub async fn fetch_by_name(&self, project_id: i32, file_name: &str) -> Result<Option<CashFile>, AppErr> {
        Ok(sqlx::query_as(concat!(
            select!(),
            " WHERE project_id = ? AND file_name = ? AND is_deleted = FALSE"
        ))
        .bind(project_id)
        .bind(file_name)
        .fetch_optional(self.pool)
        .await?)
    }

    pub async fn begin(&self) -> Result<Transaction<'static, MySql>, AppErr> {
        Ok(self.pool.begin().await?)
    }

    /// Inserts a row and returns its id, or `None` when an active file with this name exists.
    /// The insert holds the unique-key lock until `tx` ends, so a concurrent upload of the same
    /// name waits and then sees the duplicate.
    pub async fn insert(
        tx: &mut Transaction<'static, MySql>,
        project_id: i32,
        file_name: &str,
        file_size: i64,
        content_type: &str,
    ) -> Result<Option<u64>, AppErr> {
        let result = sqlx::query(
            "INSERT INTO tbl_cash_file (project_id, file_name, file_size, content_type) VALUES (?, ?, ?, ?)",
        )
        .bind(project_id)
        .bind(file_name)
        .bind(file_size)
        .bind(content_type)
        .execute(&mut **tx)
        .await;
        match result {
            Ok(result) => Ok(Some(result.last_insert_id())),
            Err(sqlx::Error::Database(db)) if db.is_unique_violation() => Ok(None),
            Err(err) => Err(err.into()),
        }
    }

    pub async fn set_s3_key(
        tx: &mut Transaction<'static, MySql>,
        cash_file_id: u64,
        s3_key: &str,
    ) -> Result<(), AppErr> {
        sqlx::query("UPDATE tbl_cash_file SET s3_key = ? WHERE cash_file_id = ?")
            .bind(s3_key)
            .bind(cash_file_id)
            .execute(&mut **tx)
            .await?;
        Ok(())
    }

    /// After the content was replaced (image edit): new size, and PROCESSED becomes MODIFIED.
    pub async fn mark_replaced(&self, cash_file_id: u64, file_size: i64) -> Result<(), AppErr> {
        sqlx::query(
            "UPDATE tbl_cash_file SET file_size = ?,
                process_status = CASE WHEN process_status = 'PROCESSED' THEN 'MODIFIED' ELSE process_status END
             WHERE cash_file_id = ? AND is_deleted = FALSE",
        )
        .bind(file_size)
        .bind(cash_file_id)
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Returns false when no active row matched.
    pub async fn set_remark(&self, project_id: i32, cash_file_id: u64, remark: &str) -> Result<bool, AppErr> {
        let result = sqlx::query(
            "UPDATE tbl_cash_file SET remark = ? WHERE cash_file_id = ? AND project_id = ? AND is_deleted = FALSE",
        )
        .bind(remark)
        .bind(cash_file_id)
        .bind(project_id)
        .execute(self.pool)
        .await?;
        Ok(result.rows_affected() > 0)
    }

    /// Renames an active file; PROCESSED becomes MODIFIED because the name carries 利用者名/部門.
    /// `Ok(None)`: no active row matched. `Ok(Some(false))`: another active file has this name.
    pub async fn rename(&self, project_id: i32, cash_file_id: u64, file_name: &str) -> Result<Option<bool>, AppErr> {
        let result = sqlx::query(
            "UPDATE tbl_cash_file SET
                process_status = CASE WHEN process_status = 'PROCESSED' AND BINARY file_name <> BINARY ?
                    THEN 'MODIFIED' ELSE process_status END,
                file_name = ?
             WHERE cash_file_id = ? AND project_id = ? AND is_deleted = FALSE",
        )
        .bind(file_name)
        .bind(file_name)
        .bind(cash_file_id)
        .bind(project_id)
        .execute(self.pool)
        .await;
        match result {
            Ok(_) => Ok(self.fetch_one(project_id, cash_file_id).await?.map(|_| true)),
            Err(sqlx::Error::Database(db)) if db.is_unique_violation() => Ok(Some(false)),
            Err(err) => Err(err.into()),
        }
    }

    /// Flags the row as deleted. Returns false when no active row matched.
    pub async fn soft_delete(&self, project_id: i32, cash_file_id: u64) -> Result<bool, AppErr> {
        let result = sqlx::query(
            "UPDATE tbl_cash_file SET is_deleted = TRUE, deleted_at = NOW()
             WHERE cash_file_id = ? AND project_id = ? AND is_deleted = FALSE",
        )
        .bind(cash_file_id)
        .bind(project_id)
        .execute(self.pool)
        .await?;
        Ok(result.rows_affected() > 0)
    }
}
