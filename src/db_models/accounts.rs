use nakusu_common::{Accounts};
use sqlx::{ MySql, MySqlConnection, MySqlPool, mysql::MySqlArguments, query::Query};

use crate::help::err::AppErr;

#[macro_export]
macro_rules! accounts_table_name {
    () => {
        "tbl_accounts"
    };
}


macro_rules! data_assignments {
    () => {
        "SET code = ?, name = ?, cost_bucket = ?, description = ?, priority = ? , is_deleted = ?"
    };
}

macro_rules! insert {
    () => {
        concat!("INSERT INTO ", accounts_table_name!(), " ", data_assignments!())
    };
}

macro_rules! update {
    () => {
        concat!("UPDATE ", accounts_table_name!(), " ", data_assignments!())
    };
}

macro_rules! select {
    () => {
        concat!(
            "SELECT 
                account_id, 
                code, 
                name, 
                cost_bucket, 
                description, 
                priority, 
                created_at, 
                updated_at
             FROM "
            , accounts_table_name!(),
            " "
        )
    };
}

fn bind_accounts_data<'q>(
    query: Query<'q, MySql, MySqlArguments>,
    account: &'q Accounts,
) -> Query<'q, MySql, MySqlArguments> {
    query
        .bind(&account.code)
        .bind(&account.name)
        .bind(&account.cost_bucket)
        .bind(&account.description)
        .bind(&account.priority)
        .bind(&account.is_deleted)
}

pub struct AccountRepo<'a> {
    pool: &'a MySqlPool,
}

impl<'a> AccountRepo<'a> {
    pub fn new(pool: &'a MySqlPool) -> Self {
        Self { pool }
    }

    pub async fn fetch_all(&self) -> Result<Vec<Accounts>, AppErr> {
        Ok(sqlx::query_as(concat!(
            select!(), " WHERE is_deleted = FALSE ")
        )
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn fetch_by_id(&self, id: i32) -> Result<Option<Accounts>, AppErr> {
        Ok(sqlx::query_as(
            concat!(select!(), " WHERE account_id = ? "),
        )
        .bind(id)
        .fetch_optional(self.pool)
        .await?)
    }


    pub async fn insert(&self, account: &Accounts) -> Result<i32, AppErr> {
        let query = sqlx::query(insert!());
        let result = bind_accounts_data(query, account).execute(self.pool).await?;
        i32::try_from(result.last_insert_id())
            .map_err(|err| AppErr::new(format!("Invalid generated account_id: {err}")))
    }

    pub async fn update(&self, account: &Accounts) -> Result<bool, AppErr> {
        let query = sqlx::query(concat!(
            update!(), " WHERE account_id = ? AND is_deleted = FALSE",
        ));
        let result = bind_accounts_data(query, account)
            .bind(account.account_id)
            .execute(self.pool)
            .await?;
        Ok(result.rows_affected() != 0)
    }

    pub async fn delete(&self, id: i32) -> Result<bool, AppErr> {
        let result = sqlx::query(
            concat!("UPDATE ",  accounts_table_name!(),  " 
            SET is_deleted = TRUE WHERE account_id = ?"),
        )
        .bind(id)
        .execute(self.pool)
        .await?;
        Ok(result.rows_affected() != 0)
    }

    // The `*_tx` variants run on the given connection (e.g. `&mut tx`) so they join its transaction.
    pub async fn insert_tx(conn: &mut MySqlConnection, account: &Accounts) -> Result<i32, AppErr> {
        let query = sqlx::query(insert!());
        let result = bind_accounts_data(query, account).execute(&mut *conn).await?;
        i32::try_from(result.last_insert_id())
            .map_err(|err| AppErr::new(format!("Invalid generated account_id: {err}")))
    }

    pub async fn update_tx(conn: &mut MySqlConnection, account: &Accounts) -> Result<bool, AppErr> {
        let query = sqlx::query(concat!(
            update!(), " WHERE account_id = ? AND is_deleted = FALSE",
        ));
        let result = bind_accounts_data(query, account)
            .bind(account.account_id)
            .execute(&mut *conn)
            .await?;
        Ok(result.rows_affected() != 0)
    }
}
