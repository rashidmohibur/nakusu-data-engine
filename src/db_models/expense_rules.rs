use nakusu_common::{MerchantExpenseRule, tax_rate_type::TaxRateType};

use sqlx::{MySql, MySqlPool, mysql::MySqlArguments, query::Query};

use crate::help::err::AppErr;


macro_rules!  table_name {
    () => {
        "tbl_merchant_expense_rules"
    };
}


macro_rules! data_assignments {
    () => {
        "SET shop_name = ?, tax_rate = ?, account_name = ?, credit_sub_account_name = ?,
              cash_sub_account_name = ?, is_stopped = ?"
    };
}

macro_rules! insert {
    () => {
        concat!("INSERT INTO ", table_name!(), " ", data_assignments!())
    };
}

macro_rules! update {
    () => {
        concat!("UPDATE ", table_name!(), " ", data_assignments!())
    };
}

macro_rules! select {
    () => {
        concat!(
            "SELECT merchant_id, shop_name, tax_rate, account_name,
                    credit_sub_account_name, cash_sub_account_name, is_stopped
             FROM "
            , table_name!(),
            " "
        )
    };
}

fn bind_rule_data<'q>(
    query: Query<'q, MySql, MySqlArguments>,
    rule: &'q MerchantExpenseRule,
) -> Query<'q, MySql, MySqlArguments> {
    query
        .bind(&rule.shop_name)
        .bind(rule.tax_rate.as_ref().map(TaxRateType::as_str))
        .bind(&rule.account_name)
        .bind(&rule.credit_sub_account_name)
        .bind(&rule.cash_sub_account_name)
        .bind(rule.is_stopped)
}

pub struct MerchantExpenseRuleRepo<'a> {
    pool: &'a MySqlPool,
}

impl<'a> MerchantExpenseRuleRepo<'a> {
    pub fn new(pool: &'a MySqlPool) -> Self {
        Self { pool }
    }

    pub async fn fetch_all(&self) -> Result<Vec<MerchantExpenseRule>, AppErr> {
        Ok(sqlx::query_as(concat!(
            select!(), " WHERE is_stopped = FALSE
             ORDER BY shop_name")
        )
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn fetch_by_id(&self, id: i32) -> Result<Option<MerchantExpenseRule>, AppErr> {
        Ok(sqlx::query_as(
            concat!(select!(), " WHERE merchant_id = ? "),
        )
        .bind(id)
        .fetch_optional(self.pool)
        .await?)
    }

    pub async fn insert(&self, rule: &MerchantExpenseRule) -> Result<i32, AppErr> {
        let query = sqlx::query(insert!());
        let result = bind_rule_data(query, rule).execute(self.pool).await?;
        i32::try_from(result.last_insert_id())
            .map_err(|err| AppErr::new(format!("Invalid generated merchant_id: {err}")))
    }

    pub async fn update(&self, id: i32, rule: &MerchantExpenseRule) -> Result<bool, AppErr> {
        let query = sqlx::query(concat!(
            update!(), " WHERE merchant_id = ? AND is_stopped = FALSE",
        ));
        let result = bind_rule_data(query, rule)
            .bind(id)
            .execute(self.pool)
            .await?;
        Ok(result.rows_affected() != 0)
    }

    pub async fn delete(&self, id: i32) -> Result<bool, AppErr> {
        let result = sqlx::query(concat!(
            "UPDATE ", table_name!(), " SET is_stopped = TRUE WHERE merchant_id = ?",
        ))
        .bind(id)
        .execute(self.pool)
        .await?;
        Ok(result.rows_affected() != 0)
    }
}
