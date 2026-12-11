use nakusu_common::upsider_nakusu_map::group;
pub use nakusu_common::UpsiderNakusuMap;
use sqlx::MySqlPool;

use crate::{
    db_models::{nakusu::Nakusu, upsider::Upsider},
    help::err::AppErr,
    nakusu_table, upsider_table,
};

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
            " AND EXISTS (SELECT 1 FROM ",
            upsider_table!(),
            " u WHERE u.is_deleted = FALSE AND u.project_id = n.project_id",
            " AND u.settlement_id = n.settlement_id)",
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
            "SELECT * FROM ",
            nakusu_table!(),
            " WHERE project_id = ? AND is_deleted = FALSE AND settlement_id <> ''",
            " ORDER BY nakusu_id",
        ))
        .bind(project_id)
        .fetch_all(self.pool)
        .await?;

        Ok(group(upsiders, nakusus))
    }
}
