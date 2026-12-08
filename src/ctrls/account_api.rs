use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post},
};
use nakusu_common::{MerchantExpenseRule};
use serde::Serialize;

use crate::{
    db_models::merchant_expense_rules::MerchantExpenseRuleRepo,
    help::{
        auth::{AccountantsTokenPolicy, RouterAuthExt},
        err::AppErr,
        state::AppState,
    },
};


#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MerchantId {
    merchant_id: i32,
}

fn validate_id(id: i32) -> Result<(), AppErr> {
    if id <= 0 {
        return Err(AppErr::with_http_status("Invalid merchant_id", 400));
    }
    Ok(())
}

fn validate_rule(rule: &MerchantExpenseRule) -> Result<(), AppErr> {
    if rule.shop_name.trim().is_empty() {
        Err(AppErr::new("Shop Name must not be empty"))
    } else if rule.tax_rate.is_none() && rule.account_name.is_none() {
        Err(AppErr::new("Either tax rate or account name have to be available"))
    } else {
        Ok(())
    }
}

fn rule_not_found() -> AppErr {
    AppErr::with_http_status("Merchant expense rule not found", 404)
}

async fn rule_list(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<MerchantExpenseRule>>, AppErr> {
    let rules = MerchantExpenseRuleRepo::new(state.pool().await?)
        .fetch_all()
        .await?;
    Ok(Json(rules))
}

async fn rule_details(
    State(state): State<Arc<AppState>>,
    Path(merchant_id): Path<i32>,
) -> Result<Json<MerchantExpenseRule>, AppErr> {
    validate_id(merchant_id)?;
    let rule = MerchantExpenseRuleRepo::new(state.pool().await?)
        .fetch_by_id(merchant_id)
        .await?
        .ok_or_else(rule_not_found)?;
    Ok(Json(rule))
}

async fn rule_create(
    State(state): State<Arc<AppState>>,
    Json(rule): Json<MerchantExpenseRule>,
) -> Result<(StatusCode, Json<MerchantId>), AppErr> {
    validate_rule(&rule)?;
    let merchant_id = MerchantExpenseRuleRepo::new(state.pool().await?)
        .insert(&rule)
        .await?;
    Ok((StatusCode::CREATED, Json(MerchantId { merchant_id })))
}

async fn rule_update(
    State(state): State<Arc<AppState>>,
    Path(merchant_id): Path<i32>,
    Json(rule): Json<MerchantExpenseRule>,
) -> Result<Json<MerchantId>, AppErr> {
    validate_id(merchant_id)?;
    validate_rule(&rule)?;
    if !MerchantExpenseRuleRepo::new(state.pool().await?)
        .update(merchant_id, &rule)
        .await?
    {
        return Err(rule_not_found());
    }
    Ok(Json(MerchantId { merchant_id }))
}

async fn rule_remove(
    State(state): State<Arc<AppState>>,
    Path(merchant_id): Path<i32>,
) -> Result<Json<MerchantId>, AppErr> {
    validate_id(merchant_id)?;
    if !MerchantExpenseRuleRepo::new(state.pool().await?)
        .delete(merchant_id)
        .await?
    {
        return Err(rule_not_found());
    }
    Ok(Json(MerchantId { merchant_id }))
}

/// Lists non-deleted merchant expense rules and supports create, replace, and soft delete.
pub fn route() -> Router<Arc<AppState>> {
    Router::new()
        .route("/merchant-rules/list", get(rule_list))
        .route("/merchant-rules/details/{merchant_id}", get(rule_details))
        .route("/merchant-rules/create", post(rule_create))
        .route("/merchant-rules/update/{merchant_id}", post(rule_update))
        .route("/merchant-rules/delete/{merchant_id}", post(rule_remove))
        .with_policy::<AccountantsTokenPolicy>()
}
