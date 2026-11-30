use std::path::Path;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use sqlx::{mysql::MySqlArguments, query::Query, FromRow, MySql, MySqlPool};

use crate::{
    db_models::crud::CrudRepository,
    help::err::AppErr,
    models::{record_type::RecordType, tax_rate_type::TaxRateType},
};

#[macro_export]
macro_rules! nakusu_table {
    () => {
        "tbl_nakusu"
    };
}

/// Missing fields fall back to defaults, so adding a column never breaks old JSON files.
#[derive(Debug, Clone, Default, Serialize, Deserialize, FromRow)]
pub struct Nakusu {
    #[sqlx(try_from = "u64")]
    pub nakusu_id: usize,
    pub row_index: i32,
    pub email: String,
    pub cardholder_name: String,
    pub settlement_id: String,
    #[serde(default, with = "optional_date")]
    pub transaction_date: Option<NaiveDate>,
    pub merchant: String,
    pub url: String,
    pub withdrawal_amount: Option<i32>,
    pub group_name: String,
    pub sub_department: Option<String>,
    pub summary: String,
    pub account: String,
    pub approval_number: String,
    #[sqlx(try_from = "String")]
    pub tax_rate: TaxRateType,
    pub registration_number: String,
    pub memo: String,
    pub image_src: String,
    pub category: String,
    #[sqlx(try_from = "String")]
    pub record_type: RecordType,
    pub user_name: String,
    pub sub_account: String,
    pub is_prepaid: bool,
    #[serde(default, with = "optional_date")]
    pub use_date: Option<NaiveDate>,
    /*
        airfare: '航空券',
        house_rent: '家賃',
        rail: '鉄道',
        lodging: '宿泊',
        event_ticket: 'イベント',
        subscription: 'サブスクリプション',
        insurance: '保険',
        training: '研修',
    */
    pub service_type: Option<String>,
    pub currency: Option<String>,
    pub receipt_language: Option<String>,
    pub tax_rate_percent: Option<f64>,
    pub tax_amount: Option<i32>,
    /// Managed by `delete`; insert/update never write it.
    #[serde(default)]
    pub is_deleted: bool,
}

mod optional_date {
    use chrono::NaiveDate;
    use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};

    pub fn serialize<S>(date: &Option<NaiveDate>, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        date.map(|date| date.format("%Y-%m-%d").to_string())
            .serialize(serializer)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Option<NaiveDate>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = Option::<String>::deserialize(deserializer)?;
        value
            .filter(|value| !value.is_empty())
            .map(|value| {
                NaiveDate::parse_from_str(&value, "%Y-%m-%d")
                    .or_else(|_| NaiveDate::parse_from_str(&value, "%Y/%m/%d"))
                    .map_err(D::Error::custom)
            })
            .transpose()
    }
}

macro_rules! nakusu_data_assignments {
    () => {
        "row_index = ?, email = ?, cardholder_name = ?, settlement_id = ?,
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
        .bind(n.row_index)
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

pub struct NakusuRepo<'a> {
    pool: &'a MySqlPool,
}

impl<'a> NakusuRepo<'a> {
    pub fn new(pool: &'a MySqlPool) -> Self {
        Self { pool }
    }
}

const FETCH_NAKUSU_BY_ID: &str = concat!(
    "SELECT * FROM ",
    nakusu_table!(),
    " WHERE nakusu_id = ? AND is_deleted = FALSE",
);

impl CrudRepository for NakusuRepo<'_> {
    type Entity = Nakusu;
    type Id = u64;

    async fn fetch_one(&self, id: u64) -> Result<Nakusu, AppErr> {
        Ok(sqlx::query_as(FETCH_NAKUSU_BY_ID)
            .bind(id)
            .fetch_one(self.pool)
            .await?)
    }

    async fn fetch_optional(&self, id: u64) -> Result<Option<Nakusu>, AppErr> {
        Ok(sqlx::query_as(FETCH_NAKUSU_BY_ID)
            .bind(id)
            .fetch_optional(self.pool)
            .await?)
    }

    async fn fetch_all(&self) -> Result<Vec<Nakusu>, AppErr> {
        Ok(sqlx::query_as(concat!(
            "SELECT * FROM ",
            nakusu_table!(),
            " WHERE is_deleted = FALSE ORDER BY nakusu_id",
        ))
        .fetch_all(self.pool)
        .await?)
    }

    /// Lets the database generate the ID; `nakusu_id` on the entity is ignored.
    async fn insert(&self, n: &Nakusu) -> Result<u64, AppErr> {
        let query = sqlx::query(concat!(
            "INSERT INTO ",
            nakusu_table!(),
            " SET ",
            nakusu_data_assignments!(),
        ));
        let result = bind_nakusu_data(query, n).execute(self.pool).await?;

        Ok(result.rows_affected())
    }

    async fn update(&self, n: &Nakusu) -> Result<u64, AppErr> {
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

    async fn delete(&self, id: u64) -> Result<u64, AppErr> {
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

#[cfg(test)]
mod repo_tests {
    use super::*;
    use sqlx::mysql::MySqlPoolOptions;

    /// Requires a MySQL with `sql/ds.sql` applied:
    /// `TEST_DB_URL=mysql://... cargo test -- --ignored`
    #[tokio::test]
    #[ignore]
    async fn crud_round_trip_hides_soft_deleted_rows() {
        // LAST_INSERT_ID() is connection-local.
        let pool = MySqlPoolOptions::new()
            .max_connections(1)
            .connect(&std::env::var("TEST_DB_URL").unwrap())
            .await
            .unwrap();
        let repo = NakusuRepo::new(&pool);
        let mut entity = Nakusu {
            row_index: 3,
            transaction_date: Some(NaiveDate::from_ymd_opt(2026, 11, 30).unwrap()),
            merchant: "O'Brien Market".into(),
            withdrawal_amount: Some(1100),
            sub_department: Some("Sales".into()),
            tax_rate: TaxRateType::EightPercent,
            record_type: RecordType::TenPercent,
            is_prepaid: true,
            use_date: Some(NaiveDate::from_ymd_opt(2026, 12, 1).unwrap()),
            tax_rate_percent: Some(8.0),
            tax_amount: Some(81),
            ..Default::default()
        };

        assert_eq!(repo.insert(&entity).await.unwrap(), 1);
        let id: u64 = sqlx::query_scalar("SELECT LAST_INSERT_ID()")
            .fetch_one(&pool)
            .await
            .unwrap();
        let row = repo.fetch_one(id).await.unwrap();
        assert_eq!(row.nakusu_id, id as usize);
        assert_eq!(row.transaction_date, entity.transaction_date);
        assert_eq!(row.merchant, entity.merchant);
        assert_eq!(row.withdrawal_amount, entity.withdrawal_amount);
        assert_eq!(row.sub_department, entity.sub_department);
        assert_eq!(row.tax_rate, TaxRateType::EightPercent);
        assert_eq!(row.record_type, RecordType::TenPercent);
        assert!(row.is_prepaid);
        assert!(!row.is_deleted);
        assert_eq!(row.use_date, entity.use_date);
        assert_eq!(row.tax_rate_percent, Some(8.0));
        assert_eq!(row.currency, None);
        assert!(repo.fetch_all().await.unwrap().iter().any(|r| r.nakusu_id == row.nakusu_id));

        entity.nakusu_id = row.nakusu_id;
        entity.withdrawal_amount = None;
        entity.sub_department = None;
        entity.use_date = None;
        entity.is_deleted = true;
        entity.tax_rate = TaxRateType::Unknown;
        assert_eq!(repo.update(&entity).await.unwrap(), 1);
        let found = repo.fetch_optional(id).await.unwrap().unwrap();
        assert_eq!(found.withdrawal_amount, None);
        assert_eq!(found.sub_department, None);
        assert_eq!(found.use_date, None);
        assert!(!found.is_deleted, "update never soft-deletes");
        assert_eq!(found.tax_rate, TaxRateType::Unknown);

        assert_eq!(repo.delete(id).await.unwrap(), 1);
        assert_eq!(repo.delete(id).await.unwrap(), 0, "already deleted");
        assert_eq!(repo.update(&entity).await.unwrap(), 0, "deleted rows are not updated");
        assert!(repo.fetch_one(id).await.is_err());
        assert!(repo.fetch_optional(id).await.unwrap().is_none());
        assert!(!repo.fetch_all().await.unwrap().iter().any(|r| r.nakusu_id == row.nakusu_id));
    }

    #[cfg(test)]
    mod date_serde_tests {
        use super::*;

        #[test]
        fn reads_legacy_date_strings_and_empty_values() {
            #[derive(Deserialize)]
            struct DateField {
                #[serde(default, with = "optional_date")]
                transaction_date: Option<NaiveDate>,
            }

            assert_eq!(
                serde_json::from_str::<DateField>(r#"{"transaction_date":"2026/10/31"}"#)
                    .unwrap()
                    .transaction_date,
                Some(NaiveDate::from_ymd_opt(2026, 10, 31).unwrap())
            );
            assert_eq!(
                serde_json::from_str::<DateField>(r#"{"transaction_date":""}"#)
                    .unwrap()
                    .transaction_date,
                None
            );
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RateSplit {
    pub rate: i32,
    pub amount: i32,
}

/// Splits a tax-included total into (base, tax). The tax is floored (切り捨て)
/// and the base is the remainder: tax = floor(|total| × rate / (100 + rate)),
/// base = total − tax (sign kept for refunds).
/// e.g. 550 @10% → (500, 50); 1000 @10% → (910, 90).
pub fn split_tax_included(total: i32, rate_percent: f64) -> (i32, i32) {
    if rate_percent <= 0.0 {
        return (total, 0);
    }
    let abs_tax = ((total.unsigned_abs() as f64) * rate_percent / (100.0 + rate_percent) + 1e-9)
        .floor() as i32;
    let tax = if total < 0 { -abs_tax } else { abs_tax };
    (total - tax, tax)
}

#[cfg(test)]
mod tax_split_tests {
    use super::split_tax_included;

    #[test]
    fn examples() {
        assert_eq!(split_tax_included(550, 10.0), (500, 50));
        assert_eq!(split_tax_included(540, 8.0), (500, 40));
        assert_eq!(split_tax_included(1000, 0.0), (1000, 0));
        assert_eq!(split_tax_included(-550, 10.0), (-500, -50));
        assert_eq!(split_tax_included(1000, 10.0), (910, 90));
        assert_eq!(split_tax_included(1000, 8.0), (926, 74));
        assert_eq!(split_tax_included(-1000, 10.0), (-910, -90));
    }
}

fn default_category() -> String {
    "".to_string()
}

fn default_user_name() -> String {
    "".to_string()
}

fn default_record_type() -> RecordType {
    RecordType::default()
}

/// On-disk JSON layout (read only: legacy `keihi_kousaihi.json` / old `cash_payment.json`).
#[derive(Deserialize)]
struct RecordStore {
    #[allow(dead_code)]
    #[serde(default)]
    version: u32,
    #[serde(default)]
    records: Vec<Nakusu>,
}

pub fn is_json_path(p: &str) -> bool {
    Path::new(p)
        .extension()
        .map(|e| e.eq_ignore_ascii_case("json"))
        .unwrap_or(false)
}

impl Nakusu {

    fn get_first_number(txt: &str) -> Option<i32> {
        let r = txt.split("_").next().unwrap_or("0");
        r.parse().ok()
    }

    pub fn get_department_code(&self) -> Option<i32> {
        Self::get_first_number(&self.group_name)
    }

    pub fn get_account_title_code(&self) -> Option<i32> {
        Self::get_first_number(&self.account)
    }

    pub fn get_sub_account_code(&self) -> Option<i32> {
        Self::get_first_number(&self.sub_account)
    }
}
