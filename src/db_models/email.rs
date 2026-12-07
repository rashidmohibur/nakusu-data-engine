use nakusu_common::mail::EmailName;
use sqlx::{ MySql, MySqlPool, mysql::MySqlArguments, query::Query};

use crate::help::err::AppErr;


macro_rules!  table_name {
    () => {
        "tbl_email"
    };
}


macro_rules! data_assignments {
    () => {
        "SET employee_id = ?, name = ?, email = ?, department = ?, is_stopped = ?"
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
            "SELECT employee_id_auto, employee_id, name, email, department,
                    is_stopped
             FROM "
            , table_name!(),
            " "
        )
    };
}

fn bind_email_data<'q>(
    query: Query<'q, MySql, MySqlArguments>,
    emails: &'q EmailName,
) -> Query<'q, MySql, MySqlArguments> {
    query
        .bind(&emails.employee_id)
        .bind(&emails.name)
        .bind(&emails.email)
        .bind(&emails.department)
        .bind(&emails.is_stopped)
}

pub struct EmailRepo<'a> {
    pool: &'a MySqlPool,
}

impl<'a> EmailRepo<'a> {
    pub fn new(pool: &'a MySqlPool) -> Self {
        Self { pool }
    }

    pub async fn fetch_all(&self) -> Result<Vec<EmailName>, AppErr> {
        tracing::error!(concat!(
            select!(), " WHERE is_stopped = FALSE
             ORDER BY department, name"));


        Ok(sqlx::query_as(concat!(
            select!(), " WHERE is_stopped = FALSE
             ORDER BY department, name")
        )
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn fetch_by_id(&self, id: i32) -> Result<Option<EmailName>, AppErr> {
        Ok(sqlx::query_as(
            concat!(select!(), " WHERE employee_id_auto = ? "),
        )
        .bind(id)
        .fetch_optional(self.pool)
        .await?)
    }


    pub async fn insert(&self, email: &EmailName) -> Result<i32, AppErr> {
        let query = sqlx::query(insert!());
        let result = bind_email_data(query, email).execute(self.pool).await?;
        i32::try_from(result.last_insert_id())
            .map_err(|err| AppErr::new(format!("Invalid generated employee_id_auto: {err}")))
    }

    pub async fn update(&self, id: i32, email: &EmailName) -> Result<bool, AppErr> {
        let query = sqlx::query(concat!(
            update!(), " WHERE employee_id_auto = ? AND is_stopped = FALSE",
        ));
        let result = bind_email_data(query, email)
            .bind(id)
            .execute(self.pool)
            .await?;
        Ok(result.rows_affected() != 0)
    }

    pub async fn delete(&self, id: i32) -> Result<bool, AppErr> {
        let result = sqlx::query(
            concat!("UPDATE ",  table_name!(),  " 
            SET is_stopped = TRUE WHERE employee_id_auto = ?"),
        )
        .bind(id)
        .execute(self.pool)
        .await?;
        Ok(result.rows_affected() != 0)
    }
}
