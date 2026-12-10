use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post},
};
use nakusu_common::{Accounts, SubAccounts, account::AccountDetails};
use serde::Serialize;

use crate::{
    db_models::{accounts::AccountRepo, acount_details::{fetch_account_details_by_id, fetch_all_account_details}, sub_accounts::SubAccountRepo}, help::{
        auth::{AccountantsTokenPolicy, RouterAuthExt}, err::AppErr, state::{self, AppState},
    },
};


#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AccountId {
    account_id: i32,
}

fn validate_id(id: i32) -> Result<(), AppErr> {
    if id <= 0 {
        return Err(AppErr::with_http_status("Invalid employee_id_auto", 400));
    }
    Ok(())
}

 
fn validate_account(ad: &mut Accounts, for_update: bool) -> Result<(), AppErr> {
    if for_update && ad.account_id.unwrap_or(-1) <= 0 {
        return Err(AppErr::with_http_status("Invalid account_id", 400));
    } else {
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
    } else {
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
    let rules = fetch_all_account_details(state.pool().await?).await?;
    Ok(Json(rules))
}

async fn account_details(
    State(state): State<Arc<AppState>>,
    Path(account_id): Path<i32>,
) -> Result<Json<AccountDetails>, AppErr> {
    tracing::error!("{}: {}", file!(), line!());
    validate_id(account_id)?;
    tracing::error!("{}: {}", file!(), line!());
    let rule = fetch_account_details_by_id(state.pool().await?, account_id)
        .await?
        .ok_or_else(|| AppErr::with_http_status("Account not found", 404))?;
    tracing::error!("{}: {}", file!(), line!());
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
        if cash.is_deleted {
            SubAccountRepo::delete(&mut tx, cash.sub_account_id.unwrap_or(-1)).await?;
        } else if cash.sub_account_id.is_none() {
            SubAccountRepo::insert(&mut tx, cash).await?;
        } else {
            // just update 
            SubAccountRepo::update(&mut tx, cash).await?;
        }
    }

    for credit in &mut rule.credit {
        if credit.is_deleted {
            SubAccountRepo::delete(&mut tx, credit.sub_account_id.unwrap_or(-1)).await?;
        } else if credit.sub_account_id.is_none() {
            SubAccountRepo::insert(&mut tx, credit).await?;
        } else {
            // just update 
            SubAccountRepo::update(&mut tx, credit).await?;
        }
    }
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
        .route("/account/update/", post(account_update))
        .route("/account/delete/{account_id}", post(account_remove))
        .with_policy::<AccountantsTokenPolicy>()
}
