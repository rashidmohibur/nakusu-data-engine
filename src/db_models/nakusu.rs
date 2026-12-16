
use sqlx::{mysql::MySqlArguments, query::Query, MySql, MySqlExecutor, MySqlPool};

use crate::help::err::AppErr;
pub use nakusu_common::Nakusu;

#[macro_export]
macro_rules! nakusu_table {
    () => {
        "tbl_nakusu"
    };
}

macro_rules! nakusu_data_assignments {
    () => {
        "project_id = ?, row_index = ?, email = ?, cardholder_name = ?, settlement_id = ?,
        transaction_date = ?, merchant = ?, url = ?, withdrawal_amount = ?,
        group_name = ?, sub_department = ?, summary = ?, account = ?, approval_number = ?,
        tax_rate = ?, registration_number = ?, memo = ?, image_src = ?,
        category = ?, record_type = ?, user_name = ?, sub_account = ?,
        is_prepaid = ?, use_date = ?, service_type = ?, currency = ?,
        receipt_language = ?, tax_rate_percent = ?, tax_amount = ?"
    };
}

fn bind_nakusu_data<'q>(
    query: Query<'q, MySql, MySqlArguments>,
    n: &'q Nakusu,
) -> Query<'q, MySql, MySqlArguments> {
    query
        .bind(n.project_id)
        .bind(n.row_index as u64)
        .bind(&n.email)
        .bind(&n.cardholder_name)
        .bind(&n.settlement_id)
        .bind(&n.transaction_date)
        .bind(&n.merchant)
        .bind(&n.url)
        .bind(n.withdrawal_amount)
        .bind(&n.group_name)
        .bind(&n.sub_department)
        .bind(&n.summary)
        .bind(&n.account)
        .bind(&n.approval_number)
        .bind(n.tax_rate.as_str())
        .bind(&n.registration_number)
        .bind(&n.memo)
        .bind(&n.image_src)
        .bind(&n.category)
        .bind(n.record_type.as_str())
        .bind(&n.user_name)
        .bind(&n.sub_account)
        .bind(n.is_prepaid)
        .bind(n.use_date)
        .bind(&n.service_type)
        .bind(&n.currency)
        .bind(&n.receipt_language)
        .bind(n.tax_rate_percent)
        .bind(n.tax_amount)
}

pub(crate) async fn insert_nakusu<'e>(
    executor: impl MySqlExecutor<'e>,
    n: &Nakusu,
) -> Result<u64, AppErr> {
    let query = sqlx::query(concat!(
        "INSERT INTO ",
        nakusu_table!(),
        " SET ",
        nakusu_data_assignments!(),
    ));
    let result = bind_nakusu_data(query, n).execute(executor).await?;
    Ok(result.rows_affected())
}

pub struct NakusuRepo<'a>  {
    pool: &'a MySqlPool,
}

impl<'a> NakusuRepo<'a> {
    pub fn new(pool: &'a MySqlPool) -> Self {
        Self { pool }
    }

    pub async fn fetch_by_id(&self, nakusu_id: u64) -> Result<Option<Nakusu>, AppErr> {
        Ok(sqlx::query_as(
        concat!(nakusu_table!(), " WHERE nakusu_id = ? "),
        )
        .bind(nakusu_id)
        .fetch_optional(self.pool)
        .await?)
    }

    pub async fn fetch_by_project_id(&self, project_id: i32) -> Result<Vec<Nakusu>, AppErr> {
        Ok(sqlx::query_as(concat!(
            "SELECT * FROM ",
            nakusu_table!(),
            " WHERE project_id = ? AND is_deleted = FALSE ORDER BY settlement_id, nakusu_id",
        ))
        .bind(project_id)
        .fetch_all(self.pool)
        .await?)
    }

    /// Lets the database generate the ID; `nakusu_id` on the entity is ignored.
    pub async fn insert(&self, n: &Nakusu) -> Result<u64, AppErr> {
        insert_nakusu(self.pool, n).await
    }

    pub async fn update(&self, n: &Nakusu) -> Result<u64, AppErr> {
        let query = sqlx::query(concat!(
            "UPDATE ",
            nakusu_table!(),
            " SET ",
            nakusu_data_assignments!(),
            " WHERE nakusu_id = ? AND is_deleted = FALSE",
        ));
        let result = bind_nakusu_data(query, n)
            .bind(n.nakusu_id as u64)
            .execute(self.pool)
            .await?;

        Ok(result.rows_affected())
    }

    pub async fn delete(&self, id: u64) -> Result<u64, AppErr> {
        let result = sqlx::query(concat!(
            "UPDATE ",
            nakusu_table!(),
            " SET is_deleted = TRUE WHERE nakusu_id = ? AND is_deleted = FALSE",
        ))
        .bind(id)
        .execute(self.pool)
        .await?;

        Ok(result.rows_affected())
    }
}

