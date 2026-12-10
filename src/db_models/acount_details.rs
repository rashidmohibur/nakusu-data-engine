use nakusu_common::{CostBucket, account::{AccontSide, AccountDetails, Accounts, SubAccounts}};
use sqlx::{MySqlPool, Row, mysql::MySqlRow};

use crate::help::err::AppErr;

macro_rules! select_base { 
    () => {
        concat!(
            " SELECT
                  a.account_id
                , a.code
                , a.name
                , a.description
                , a.priority
                , CASE a.cost_bucket WHEN 'SGA' THEN 'SG&A' ELSE COALESCE(a.cost_bucket, '') END AS cost_bucket
                , a.created_at
                , a.updated_at
                , a.is_deleted
                , b.sub_account_id
                , b.code AS sub_code
                , b.name AS sub_name
                , b.side AS sub_side
                , b.description AS sub_description
                , b.priority AS sub_priority
                , b.is_deleted as sub_is_deleted
            FROM ",
            crate::accounts_table_name!(),
            " a LEFT JOIN ",
            crate::sub_account_table_name!(),
            " b ON a.account_id = b.account_id
            ORDER BY a.account_id, b.sub_account_id"
        )
    }
}

fn collect(rows: Vec<MySqlRow>) -> Result<Vec<AccountDetails>, AppErr> {
    let mut details: Vec<AccountDetails> = Vec::new();
    for row in rows {
        let account_id = decode_id(row.try_get("account_id")?, "account_id")?;
        if details.last().and_then(|entry| entry.account.account_id) != Some(account_id) {
        let _r:Option<i32> = Some(account_id);
                let _r: String = row.try_get("code")?;
                let _r: String = row.try_get("name")?;
                let _r: CostBucket = row.try_get("cost_bucket")?;
                let _r: String = row.try_get("description")?;
                let _r: i32 = row.try_get("priority")?;
                let _r: bool = row.try_get("is_deleted")?;
            details.push(AccountDetails {
                account: Accounts {
                    account_id: Some(account_id),
                    code: row.try_get("code")?,
                    name: row.try_get("name")?,
                    cost_bucket: row.try_get("cost_bucket")?,
                    description: row.try_get("description")?,
                    priority: row.try_get("priority")?,
                    is_deleted: row.try_get("is_deleted")?,
                    created_at: None,
                    updated_at: None,
                },
                cash: Vec::new(),
                credit: Vec::new(),
            });
        }
        if let Some(sub_account_id) = row.try_get::<Option<u64>, _>("sub_account_id")? {
            let sub_account = SubAccounts {
                sub_account_id: Some(decode_id(sub_account_id, "sub_account_id")?),
                account_id,
                code: row.try_get("sub_code")?,
                name: row.try_get("sub_name")?,
                side: row.try_get("sub_side")?,
                description: row.try_get("sub_description")?,
                priority: row.try_get("sub_priority")?,
                is_deleted: row.try_get("sub_is_deleted")?,
                created_at: None,
                updated_at: None,
            };
            let entry = details
                .last_mut()
                .expect("the current account was added before its subaccounts");
            match sub_account.side {
                AccontSide::CASH => entry.cash.push(sub_account),
                AccontSide::CREDIT => entry.credit.push(sub_account),
            }
        }
    }
    Ok(details)
}

pub async fn fetch_all_account_details(pool: &MySqlPool) -> Result<Vec<AccountDetails>, AppErr> {
    let rows = sqlx::query(concat!("SELECT * FROM (", select_base!(), ") a WHERE a.is_deleted = FALSE AND a.sub_is_deleted = FALSE ORDER BY cost_bucket")).fetch_all(pool).await?;
    collect(rows)
}


pub async fn fetch_account_details_by_id(pool: &MySqlPool, account_id: i32) -> Result<Option<AccountDetails>, AppErr> {
    let rows = sqlx::query(concat!("SELECT * FROM (", select_base!(), ") a WHERE account_id = ? AND a.is_deleted = FALSE AND a.sub_is_deleted = FALSE ORDER BY cost_bucket")).bind(account_id).fetch_all(pool).await?;
    Ok(collect(rows)?.pop())
}

fn decode_id(id: u64, column: &str) -> Result<i32, AppErr> {
    i32::try_from(id).map_err(|err| AppErr::new(format!("Invalid {column} {id}: {err}")))
}

