use nakusu_common::SubAccounts;
use sqlx::{ MySql, MySqlConnection, MySqlPool, mysql::MySqlArguments, query::Query};

use crate::help::err::AppErr;


#[macro_export]
macro_rules!  sub_account_table_name {
    () => {
        "tbl_sub_accounts"
    };
}


macro_rules! data_assignments {
    () => {
        "SET account_id = ?, side = ?, code = ?, name = ?, description = ?, priority = ?, is_deleted = ?"
    };
}

// Upsert on uq_account_side_subcode (account_id, side, code, active_key), so only an active
// row with the same code is updated. LAST_INSERT_ID(expr) makes last_insert_id() return
// the existing row's id when the row is updated instead of inserted.
macro_rules! insert {
    () => {
        concat!(
            "INSERT INTO ", sub_account_table_name!(), " ", data_assignments!(),
            " AS new ON DUPLICATE KEY UPDATE
                sub_account_id = LAST_INSERT_ID(sub_account_id),
                name = new.name,
                description = new.description,
                priority = new.priority,
                is_deleted = new.is_deleted"
        )
    };
}

macro_rules! update {
    () => {
        concat!("UPDATE ", sub_account_table_name!(), " ", data_assignments!())
    };
}

///
/// 
/// macro_rules! select {
///     () => {
///         concat!(
///             "SELECT
///                 sub_account_id, 
///                 account_id, 
///                 code, 
///                 name, 
///                 side, 
///                 description, 
///                 priority, 
///                 is_deleted, 
///                 created_at, 
///                 updated_at
///              FROM "
///             , sub_account_table_name!(),
///             " "
///         )
///     };
/// }
/// 

fn bind_sub_account_data<'q>(
    query: Query<'q, MySql, MySqlArguments>,
    sub_account: &'q SubAccounts,
) -> Query<'q, MySql, MySqlArguments> {
    query
        .bind(&sub_account.account_id)
        .bind(&sub_account.side)
        .bind(&sub_account.code)
        .bind(&sub_account.name)
        .bind(&sub_account.description)
        .bind(&sub_account.priority)
        .bind(&sub_account.is_deleted)
}

pub struct SubAccountRepo<'a> {
    pool: &'a MySqlPool,
}

impl<'a> SubAccountRepo<'a> {
    pub fn new(pool: &'a MySqlPool) -> Self {
        Self { pool }
    }

    pub async fn delete_by_account_id(&self, id: i32) -> Result<bool, AppErr> {
        let result = sqlx::query(
            concat!("UPDATE ",  sub_account_table_name!(),  " 
            SET is_deleted = TRUE WHERE account_id = ?"),
        )
        .bind(id)
        .execute(self.pool)
        .await?;
        Ok(result.rows_affected() != 0)
    }

    pub async fn insert(conn: &mut MySqlConnection, sub_account: &SubAccounts) -> Result<i32, AppErr> {
        let query = sqlx::query(insert!());
        let result = bind_sub_account_data(query, sub_account).execute(&mut *conn).await?;
        i32::try_from(result.last_insert_id())
            .map_err(|err| AppErr::new(format!("Invalid generated sub_account_id: {err}")))
    }

    pub async fn update(conn: &mut MySqlConnection, sub_account: &SubAccounts) -> Result<bool, AppErr> {
        let query = sqlx::query(concat!(
            update!(), " WHERE sub_account_id = ? AND is_deleted = FALSE",
        ));
        let result = bind_sub_account_data(query, sub_account)
            .bind(sub_account.sub_account_id)
            .execute(&mut *conn)
            .await?;
        Ok(result.rows_affected() != 0)
    }

    pub async fn delete(conn: &mut MySqlConnection, id: i32) -> Result<bool, AppErr> {
        let result = sqlx::query(
            concat!("UPDATE ",  sub_account_table_name!(),  " 
            SET is_deleted = TRUE WHERE sub_account_id = ?"),
        )
        .bind(id)
        .execute(&mut *conn)
        .await?;
        Ok(result.rows_affected() != 0)
    }
}
