use std::collections::HashMap;

use nakusu_common::cash::{Cash, CashFileRows, SaveCashRows};
use sqlx::MySqlPool;

use crate::{db_models::cash_file::CashFileRepo, help::err::AppErr};

macro_rules! columns {
    () => {
        "cash_id, project_id, cash_file_id, row_index, record_type, employee, email,
    group_name, transaction_date, merchant, amount, summary, account, sub_account, approval_number,
    tax_rate, tax_rate_percent, registration_number, memo, category, user_name, is_prepaid, use_date,
    service_type, currency, receipt_language"
    };
}

pub struct CashRepo<'a> {
    pool: &'a MySqlPool,
}

impl<'a> CashRepo<'a> {
    pub fn new(pool: &'a MySqlPool) -> Self {
        Self { pool }
    }

    /// Every active file of the project (same order as the file list) with its active rows.
    pub async fn fetch_by_project(&self, project_id: i32) -> Result<Vec<CashFileRows>, AppErr> {
        let files = CashFileRepo::new(self.pool).fetch_by_project(project_id).await?;
        let rows: Vec<Cash> = sqlx::query_as(concat!(
            "SELECT ",
            columns!(),
            " FROM tbl_cash WHERE project_id = ? AND is_deleted = FALSE ORDER BY cash_file_id, row_index, cash_id"
        ))
        .bind(project_id)
        .fetch_all(self.pool)
        .await?;
        let mut by_file: HashMap<u64, Vec<Cash>> = HashMap::new();
        for row in rows {
            by_file.entry(row.cash_file_id).or_default().push(row);
        }
        Ok(files
            .into_iter()
            .map(|file| {
                let rows = by_file.remove(&file.cash_file_id).unwrap_or_default();
                CashFileRows { file, rows }
            })
            .collect())
    }

    /// Replaces the rows of one file and sets its status in one transaction. Old rows are
    /// soft-deleted; `cash_id` of the new rows is ignored.
    pub async fn save(&self, project_id: i32, req: &SaveCashRows) -> Result<(), AppErr> {
        if req
            .rows
            .iter()
            .any(|r| r.project_id != project_id || r.cash_file_id != req.cash_file_id)
        {
            return Err(AppErr::with_http_status("Project ID or file ID mismatch", 400));
        }

        let mut tx = self.pool.begin().await?;
        let found: Option<u64> = sqlx::query_scalar(
            "SELECT cash_file_id FROM tbl_cash_file
             WHERE cash_file_id = ? AND project_id = ? AND is_deleted = FALSE FOR UPDATE",
        )
        .bind(req.cash_file_id)
        .bind(project_id)
        .fetch_optional(&mut *tx)
        .await?;
        if found.is_none() {
            return Err(AppErr::with_http_status("File not found", 404));
        }

        sqlx::query("UPDATE tbl_cash_file SET process_status = ? WHERE cash_file_id = ?")
            .bind(req.process_status.as_str())
            .bind(req.cash_file_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE tbl_cash SET is_deleted = TRUE WHERE cash_file_id = ? AND is_deleted = FALSE")
            .bind(req.cash_file_id)
            .execute(&mut *tx)
            .await?;
        for r in &req.rows {
            sqlx::query(
                "INSERT INTO tbl_cash SET project_id = ?, cash_file_id = ?, row_index = ?,
                    record_type = ?, employee = ?, email = ?, group_name = ?, transaction_date = ?,
                    merchant = ?, amount = ?, summary = ?, account = ?, sub_account = ?,
                    approval_number = ?, tax_rate = ?, tax_rate_percent = ?, registration_number = ?,
                    memo = ?, category = ?, user_name = ?, is_prepaid = ?, use_date = ?,
                    service_type = ?, currency = ?, receipt_language = ?",
            )
            .bind(project_id)
            .bind(req.cash_file_id)
            .bind(r.row_index)
            .bind(&r.record_type)
            .bind(&r.employee)
            .bind(&r.email)
            .bind(&r.group_name)
            .bind(r.transaction_date)
            .bind(&r.merchant)
            .bind(r.amount)
            .bind(&r.summary)
            .bind(&r.account)
            .bind(&r.sub_account)
            .bind(&r.approval_number)
            .bind(&r.tax_rate)
            .bind(r.tax_rate_percent)
            .bind(&r.registration_number)
            .bind(&r.memo)
            .bind(&r.category)
            .bind(&r.user_name)
            .bind(r.is_prepaid)
            .bind(r.use_date)
            .bind(&r.service_type)
            .bind(&r.currency)
            .bind(&r.receipt_language)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}
