use std::collections::HashMap;

use serde::Serialize;
use sqlx::MySqlPool;

use crate::{
    db_models::{nakusu::Nakusu, upsider::Upsider},
    help::err::AppErr,
    nakusu_table, upsider_table,
};

#[derive(Debug, Clone, Serialize)]
pub struct UpsiderNakusuMap {
    #[serde(flatten)]
    pub upsider: Upsider,
    pub nakusus: Vec<Nakusu>,
}

pub struct UpsiderNakusuMapRepo<'a> {
    pool: &'a MySqlPool,
}

impl<'a> UpsiderNakusuMapRepo<'a> {
    pub fn new(pool: &'a MySqlPool) -> Self {
        Self { pool }
    }

    /// Every non-deleted Upsider (ordered by id) with its non-deleted Nakusus.
    pub async fn fetch_all(&self) -> Result<Vec<UpsiderNakusuMap>, AppErr> {
        let upsiders = sqlx::query_as(concat!(
            "SELECT * FROM ",
            upsider_table!(),
            " WHERE is_deleted = FALSE ORDER BY upsider_id",
        ))
        .fetch_all(self.pool)
        .await?;

        let nakusus = sqlx::query_as(concat!(
            "SELECT n.* FROM ",
            nakusu_table!(),
            " n WHERE n.is_deleted = FALSE AND n.settlement_id <> ''",
            " AND n.settlement_id IN (SELECT u.settlement_id FROM ",
            upsider_table!(),
            " u WHERE u.is_deleted = FALSE)",
            " ORDER BY n.nakusu_id",
        ))
        .fetch_all(self.pool)
        .await?;

        Ok(group(upsiders, nakusus))
    }

    /// Same as `fetch_all`, limited to Upsiders in one project.
    pub async fn fetch_by_project_id(
        &self,
        project_id: i32,
    ) -> Result<Vec<UpsiderNakusuMap>, AppErr> {
        let upsiders = sqlx::query_as(concat!(
            "SELECT * FROM ",
            upsider_table!(),
            " WHERE project_id = ? AND is_deleted = FALSE ORDER BY upsider_id",
        ))
        .bind(project_id)
        .fetch_all(self.pool)
        .await?;

        let nakusus = sqlx::query_as(concat!(
            "SELECT n.* FROM ",
            nakusu_table!(),
            " n WHERE n.is_deleted = FALSE AND n.settlement_id <> ''",
            " AND n.settlement_id IN (SELECT u.settlement_id FROM ",
            upsider_table!(),
            " u WHERE u.project_id = ? AND u.is_deleted = FALSE)",
            " ORDER BY n.nakusu_id",
        ))
        .bind(project_id)
        .fetch_all(self.pool)
        .await?;

        Ok(group(upsiders, nakusus))
    }
}

/// Empty settlement IDs never match, so blank rows aren't cross-linked.
fn group(upsiders: Vec<Upsider>, nakusus: Vec<Nakusu>) -> Vec<UpsiderNakusuMap> {
    let mut by_settlement: HashMap<String, Vec<Nakusu>> = HashMap::new();
    for n in nakusus {
        by_settlement.entry(n.settlement_id.clone()).or_default().push(n);
    }

    upsiders
        .into_iter()
        .map(|upsider| {
            let nakusus = if upsider.settlement_id.is_empty() {
                Vec::new()
            } else {
                by_settlement.get(&upsider.settlement_id).cloned().unwrap_or_default()
            };
            UpsiderNakusuMap { upsider, nakusus }
        })
        .collect()
}

#[cfg(test)]
mod repo_tests {
    use super::*;
    use crate::db_models::{crud::CrudRepository, nakusu::NakusuRepo, upsider::UpsiderRepo};
    use sqlx::mysql::MySqlPoolOptions;

    /// Requires a MySQL with `sql/ds.sql` applied:
    /// `TEST_DB_URL=mysql://... cargo test -- --ignored`
    #[tokio::test]
    #[ignore]
    async fn groups_nakusus_under_matching_upsider() {
        let pool = MySqlPoolOptions::new()
            .max_connections(1)
            .connect(&std::env::var("TEST_DB_URL").unwrap())
            .await
            .unwrap();
        let tag = format!("map-test-{}", std::process::id());
        let settlement = |s: &str| format!("{tag}-{s}");

        let upsider = |settlement_id: String| Upsider {
            settlement_id,
            ..crate::db_models::upsider::tests::sample(0)
        };
        let project_id = i32::MAX;
        let nakusu = |settlement_id: String, row_index: i32| Nakusu {
            settlement_id,
            row_index,
            ..Default::default()
        };

        let upsiders = UpsiderRepo::new(&pool);
        let nakusus = NakusuRepo::new(&pool);
        upsiders.insert(&upsider(settlement("a"))).await.unwrap();
        upsiders.insert(&upsider(settlement("b"))).await.unwrap();
        upsiders
            .insert(&Upsider {
                project_id,
                ..upsider(settlement("c"))
            })
            .await
            .unwrap();
        nakusus.insert(&nakusu(settlement("c"), 5)).await.unwrap();
        nakusus.insert(&nakusu(settlement("a"), 1)).await.unwrap();
        nakusus.insert(&nakusu(settlement("a"), 2)).await.unwrap();
        nakusus.insert(&nakusu(settlement("a"), 3)).await.unwrap();
        let deleted: u64 = sqlx::query_scalar("SELECT LAST_INSERT_ID()")
            .fetch_one(&pool)
            .await
            .unwrap();
        nakusus.delete(deleted).await.unwrap();
        nakusus.insert(&nakusu(settlement("orphan"), 4)).await.unwrap();

        let all = UpsiderNakusuMapRepo::new(&pool).fetch_all().await.unwrap();
        let find = |s: String| all.iter().find(|m| m.upsider.settlement_id == s).unwrap();

        let a: Vec<i32> = find(settlement("a")).nakusus.iter().map(|n| n.row_index).collect();
        assert_eq!(a, [1, 2], "soft-deleted nakusu excluded");
        assert!(find(settlement("b")).nakusus.is_empty());

        let json = serde_json::to_value(find(settlement("a"))).unwrap();
        assert_eq!(json["settlement_id"], settlement("a"), "upsider columns are flattened");
        assert_eq!(json["nakusus"].as_array().unwrap().len(), 2);

        let month = UpsiderNakusuMapRepo::new(&pool)
            .fetch_by_project_id(project_id)
            .await
            .unwrap();
        assert_eq!(month.len(), 1, "only the requested project");
        assert_eq!(month[0].upsider.project_id, project_id);
        assert_eq!(month[0].upsider.settlement_id, settlement("c"));
        assert_eq!(month[0].nakusus.len(), 1);
    }
}
