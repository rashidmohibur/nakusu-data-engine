use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State},
    routing::{get, post},
};
use nakusu_common::{Accounts, SubAccounts, account::AccountDetails};
use tracing::error;

use crate::{
    db_models::{accounts::AccountRepo, acount_details::{fetch_account_details_by_id, fetch_all_account_details}, sub_accounts::SubAccountRepo}, help::{
        auth::{AccountantsTokenPolicy, RouterAuthExt}, err::AppErr, state::AppState,
    },
};

fn validate_id(id: i32) -> Result<(), AppErr> {
    if id <= 0 {
        return Err(AppErr::with_http_status("Invalid employee_id_auto", 400));
    }
    Ok(())
}

 
fn validate_account(ad: &mut Accounts, for_update: bool) -> Result<(), AppErr> {
    if for_update && ad.account_id.unwrap_or(-1) <= 0 {
        return Err(AppErr::with_http_status("Invalid account_id", 400));
    }
    if !for_update {
        ad.account_id = None;
    }

    let name = ad.name.trim();
    if name.is_empty() {
        return Err(AppErr::with_http_status("Invalid account name", 400));
    } else {
        ad.name = name.to_string();
    }
    let code = ad.code.trim();
    if !code.is_empty() && code.chars().all(|c| c.is_ascii_digit()) {
        ad.code = code.to_string();
    } else {
        return Err(AppErr::with_http_status("Invalid account code must have to be number", 400));
    }

    let description = ad.description.trim();
    if description.is_empty() {
        return Err(AppErr::with_http_status("Invalid account name", 400));
    } else {
        ad.description = description.to_string();
    }
    if !for_update {
        ad.is_deleted = false;
    }
    Ok(())
}

fn validate_sub_account(ad: &mut SubAccounts, for_update: bool) -> Result<(), AppErr> {
    if for_update && ad.sub_account_id.unwrap_or(0) < 0 { // just to make sure we are not getting -1
        return Err(AppErr::with_http_status("Invalid sub_account_id", 400));
    }
    if !for_update || ad.sub_account_id == Some(0) {
        ad.sub_account_id = None;
    }

    if for_update && ad.account_id<= 0 {
        return Err(AppErr::with_http_status("Invalid account_id", 400));
    }
    let name = ad.name.trim();
    if name.is_empty() {
        return Err(AppErr::with_http_status("Invalid sub account name", 400));
    } else {
        ad.name = name.to_string();
    }
    let code = ad.code.trim();
    if !code.is_empty() && code.chars().all(|c| c.is_ascii_digit()) {
        ad.code = code.to_string();
    } else {
        return Err(AppErr::with_http_status("Invalid sub account code must have to be number", 400));
    }

    let description = ad.description.trim();
    if description.is_empty() {
        return Err(AppErr::with_http_status("Invalid sub account name", 400));
    } else {
        ad.description = description.to_string();
    }
    if !for_update {
        ad.is_deleted = false;
    }
    Ok(())
}

fn validate_and_sanitize(ad: &mut AccountDetails, for_update: bool) -> Result<(), AppErr> {
    validate_account(&mut ad.account, for_update)?;
    for sa in &mut ad.cash {
        validate_sub_account(sa, for_update)?;
    }
    for sa in &mut ad.credit {
        validate_sub_account(sa, for_update)?;
    }
    Ok(())
}

async fn accounts_list(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<AccountDetails>>, AppErr> {
    let rules = fetch_all_account_details(state.pool().await?).await;
    let rules = match rules {
        Ok(rules) => rules,
        Err(e) => {
            error!("Account list creation failed: {e}");
            return Err(e);
        }
    };
    Ok(Json(rules))
}

async fn account_details(
    State(state): State<Arc<AppState>>,
    Path(account_id): Path<i32>,
) -> Result<Json<AccountDetails>, AppErr> {
    match validate_id(account_id) {
        Ok(_) => {},
        Err(e) => {
            error!("Validation Error: {e}");
            return Err(e);
        }
    };
    let rule = fetch_account_details_by_id(state.pool().await?, account_id)
        .await?
        .ok_or_else(|| AppErr::with_http_status("Account not found", 404))?;
    Ok(Json(rule))
}


async fn account_create(
    State(state): State<Arc<AppState>>,
    Json(rule): Json<AccountDetails>,
) -> Result<Json<Vec<AccountDetails>>, AppErr> {
    let mut rule = rule;
    rule.account.priority = 50;
    validate_and_sanitize(&mut rule, false)?;
    // Complete the account Details Regsitration
    // The whole registration must success only if all the registration is successfull. 
    let pool = state.pool.get().ok_or(AppErr::new("Not initialized"))?;
    let mut tx = pool.begin().await?;
    let account_id = AccountRepo::insert_tx(&mut tx, &rule.account).await?;
    for cash in &mut rule.cash {
        cash.account_id = account_id;
        SubAccountRepo::insert(&mut tx, cash).await?;
    }

    for credit in &mut rule.credit {
        credit.account_id = account_id;
        SubAccountRepo::insert(&mut tx, credit).await?;
    }
    tx.commit().await?;
    accounts_list(State(state)).await
}

async fn account_update(
    State(state): State<Arc<AppState>>,
    Json(rule): Json<AccountDetails>,
) -> Result<Json<Vec<AccountDetails>>, AppErr> {
    let mut rule = rule;
    validate_and_sanitize(&mut rule, true)?;
    // Complete the account Details Regsitration
    // The whole registration must success only if all the registration is successfull. 
    let pool = state.pool.get().ok_or(AppErr::new("Not initialized"))?;
    let mut tx = pool.begin().await?;
    AccountRepo::update_tx(&mut tx, &rule.account).await?;
    for cash in &mut rule.cash {
        tracing::error!("{}:{}", file!(), line!());
        if cash.is_deleted {
            tracing::error!("{}:{}", file!(), line!());
            SubAccountRepo::delete(&mut tx, cash.sub_account_id.unwrap_or(-1)).await?;
            tracing::error!("{}:{}", file!(), line!());
        } else if cash.sub_account_id.is_none() {
            tracing::error!("{}:{}", file!(), line!());
            SubAccountRepo::insert(&mut tx, cash).await?;
            tracing::error!("{}:{}", file!(), line!());
        } else {
            // just update 
            tracing::error!("{}:{}", file!(), line!());
            SubAccountRepo::update(&mut tx, cash).await?;
            tracing::error!("{}:{}", file!(), line!());
        }
    }
    tracing::error!("{}:{}", file!(), line!());
    for credit in &mut rule.credit {
        tracing::error!("{}:{}", file!(), line!());
        if credit.is_deleted {
            tracing::error!("{}:{}", file!(), line!());
            SubAccountRepo::delete(&mut tx, credit.sub_account_id.unwrap_or(-1)).await?;
            tracing::error!("{}:{}", file!(), line!());
        } else if credit.sub_account_id.is_none() {
            tracing::error!("{}:{}", file!(), line!());
            SubAccountRepo::insert(&mut tx, credit).await?;
            tracing::error!("{}:{}", file!(), line!());
        } else {
            // just update 
            tracing::error!("{}:{}", file!(), line!());
            SubAccountRepo::update(&mut tx, credit).await?;
            tracing::error!("{}:{}", file!(), line!());
        }
    }
    tracing::error!("{}:{}", file!(), line!());
    tx.commit().await?;
    accounts_list(State(state)).await
}

async fn account_remove(
    State(state): State<Arc<AppState>>,
    Path(account_id): Path<i32>,
) -> Result<Json<Vec<AccountDetails>>, AppErr> {
    // Complete the account Details Regsitration
    // The whole registration must success only if all the registration is successfull. 
    let pool = state.pool.get().ok_or(AppErr::new("Not initialized"))?;
    let tx = pool.begin().await?;
    let repo_account = AccountRepo::new(pool);
    let reposub_account = SubAccountRepo::new(pool);
    repo_account.delete(account_id).await?;
    reposub_account.delete_by_account_id(account_id).await?;
    tx.commit().await?;
    accounts_list(State(state)).await
}

/// Lists non-deleted merchant expense rules and supports create, replace, and soft delete.
pub fn route() -> Router<Arc<AppState>> {
    Router::new()
        .route("/account/list", get(accounts_list))
        .route("/account/details/{account_id}", get(account_details))
        .route("/account/create", post(account_create))
        .route("/account/update", post(account_update))
        .route("/account/delete/{account_id}", post(account_remove))
        .with_policy::<AccountantsTokenPolicy>()
}

#[cfg(test)]
mod tests {
    use nakusu_common::account::{AccontSide, CostBucket};
    use axum::response::IntoResponse;
    use sqlx::MySqlPool;

    use super::*;

    /// Requires a test MySQL with `sql/ds.sql` applied and `TEST_DB_URL` set.
    #[tokio::test]
    #[ignore]
    async fn inserts_sub_account_and_updates_it_by_id() {
        let pool = MySqlPool::connect(&std::env::var("TEST_DB_URL").unwrap())
            .await
            .unwrap();
        let mut tx = pool.begin().await.unwrap();
        let mut account = Accounts {
            account_id: None,
            code: "998700".into(),
            name: "Test account".into(),
            cost_bucket: CostBucket::COGS,
            description: "Test account description".into(),
            priority: 50,
            is_deleted: false,
            created_at: None,
            updated_at: None,
        };
        let account_id = AccountRepo::insert_tx(&mut tx, &account).await.unwrap();
        let mut sub_account = SubAccounts {
            sub_account_id: None,
            account_id,
            code: "318".into(),
            name: "Original name".into(),
            side: AccontSide::CREDIT,
            description: "Test sub-account description".into(),
            priority: 31,
            is_deleted: false,
            created_at: None,
            updated_at: None,
        };
        validate_sub_account(&mut sub_account, true).unwrap();
        assert!(sub_account.sub_account_id.is_none());
        let id = SubAccountRepo::insert(&mut tx, &sub_account).await.unwrap();
        assert!(id > 0);

        let saved: (u64, String, String, String) = sqlx::query_as(
            "SELECT account_id, CAST(side AS CHAR), code, name FROM tbl_sub_accounts WHERE sub_account_id = ?",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
        assert_eq!(
            saved,
            (u64::try_from(account_id).unwrap(), "CREDIT".into(), "318".into(), "Original name".into()),
        );

        account.account_id = Some(account_id);
        sub_account.sub_account_id = Some(id);
        sub_account.name = "Updated name".into();
        validate_account(&mut account, true).unwrap();
        validate_sub_account(&mut sub_account, true).unwrap();
        assert_eq!(account.account_id, Some(account_id));
        assert_eq!(sub_account.sub_account_id, Some(id));
        assert!(SubAccountRepo::update(&mut tx, &sub_account).await.unwrap());
        let name: String = sqlx::query_scalar(
            "SELECT name FROM tbl_sub_accounts WHERE sub_account_id = ?",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
        assert_eq!(name, "Updated name");

        sub_account.sub_account_id = None;
        sub_account.name = "Upserted name".into();
        let upserted_id = SubAccountRepo::insert(&mut tx, &sub_account).await.unwrap();
        assert_eq!(upserted_id, id);
        assert_eq!(SubAccountRepo::insert(&mut tx, &sub_account).await.unwrap(), id);
        let (count, name): (i64, String) = sqlx::query_as(
            "SELECT COUNT(*), MAX(name) FROM tbl_sub_accounts WHERE account_id = ?",
        )
        .bind(account_id)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
        assert_eq!((count, name), (1, "Upserted name".into()));

        assert!(SubAccountRepo::delete(&mut tx, id).await.unwrap());
        sub_account.sub_account_id = None;
        sub_account.code = "319".into();
        let other_id = SubAccountRepo::insert(&mut tx, &sub_account).await.unwrap();
        assert_ne!(other_id, id);
        sub_account.sub_account_id = Some(other_id);
        sub_account.code = "318".into();
        assert!(SubAccountRepo::update(&mut tx, &sub_account).await.unwrap());

        sub_account.sub_account_id = None;
        sub_account.code = "320".into();
        let third_id = SubAccountRepo::insert(&mut tx, &sub_account).await.unwrap();
        sub_account.sub_account_id = Some(third_id);
        sub_account.code = "318".into();
        let err = SubAccountRepo::update(&mut tx, &sub_account).await.unwrap_err();
        assert_eq!(err.into_response().status(), axum::http::StatusCode::CONFLICT);
        tx.rollback().await.unwrap();
    }
}
