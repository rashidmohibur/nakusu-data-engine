use nakusu_common::upsider_nakusu_map::group;
pub use nakusu_common::UpsiderNakusuMap;
use sqlx::MySqlPool;

use crate::{
    db_models::{
        nakusu::{Nakusu, insert_nakusu},
        upsider::{Upsider, encode_receipt_file_names},
    },
    help::err::AppErr,
    nakusu_table, upsider_table,
};

pub struct UpsiderNakusuMapRepo<'a> {
    pool: &'a MySqlPool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use nakusu_common::ProcessStatus;

    /// Requires a test MySQL with `sql/ds.sql` applied and `TEST_DB_URL` set.
    #[tokio::test]
    #[ignore]
    async fn save_replaces_only_the_matching_project_and_settlement() {
        let pool = MySqlPool::connect(&std::env::var("TEST_DB_URL").unwrap())
            .await
            .unwrap();
        let create_project = || {
            sqlx::query("INSERT INTO tbl_project (project_directory) VALUES ('save-test')")
                .execute(&pool)
        };
        let project_id = i32::try_from(create_project().await.unwrap().last_insert_id()).unwrap();
        let other_project_id =
            i32::try_from(create_project().await.unwrap().last_insert_id()).unwrap();

        for (project, settlement, date) in [
            (project_id, "target", "2026-11-01"),
            (project_id, "other", "2026-11-01"),
            (project_id, "TARGET", "2026-11-02"),
            (other_project_id, "target", "2026-11-01"),
        ] {
            sqlx::query(
                "INSERT INTO tbl_upsider (project_id, row_index, transaction_date, settlement_id)
                 VALUES (?, 1, ?, ?)",
            )
            .bind(project)
            .bind(date)
            .bind(settlement)
            .execute(&pool)
            .await
            .unwrap();
        }

        let repo = UpsiderNakusuMapRepo::new(&pool);
        let mut rows = repo.fetch_by_project_id(project_id).await.unwrap();
        let mut target = rows.remove(0);
        assert_eq!(target.upsider.settlement_id, "target");
        let generated = Nakusu::convert_from_upsider_to_nakusu(target.upsider.clone());
        assert_eq!(generated.project_id, project_id);
        assert_eq!(generated.settlement_id, "target");
        target.nakusus = vec![generated];
        target.upsider.status = ProcessStatus::Processed;
        repo.save(project_id, &target).await.unwrap();

        let mut other = rows.remove(0);
        other.nakusus = vec![Nakusu::convert_from_upsider_to_nakusu(other.upsider.clone())];
        repo.save(project_id, &other).await.unwrap();
        let mut case_variant = rows.remove(0);
        case_variant.nakusus =
            vec![Nakusu::convert_from_upsider_to_nakusu(case_variant.upsider.clone())];
        repo.save(project_id, &case_variant).await.unwrap();
        let mut other_project = repo.fetch_by_project_id(other_project_id).await.unwrap().remove(0);
        other_project.nakusus =
            vec![Nakusu::convert_from_upsider_to_nakusu(other_project.upsider.clone())];
        repo.save(other_project_id, &other_project).await.unwrap();

        let mut saved = repo.fetch_by_project_id(project_id).await.unwrap().remove(0);
        assert_eq!(saved.upsider.status, ProcessStatus::Processed);
        assert_eq!(saved.nakusus.len(), 1);
        let original_id = saved.nakusus[0].nakusu_id;
        saved.nakusus[0].merchant = "replacement".into();
        repo.save(project_id, &saved).await.unwrap();

        let current = repo.fetch_by_project_id(project_id).await.unwrap();
        assert_eq!(current[0].nakusus.len(), 1);
        assert_eq!(current[0].nakusus[0].merchant, "replacement");
        assert_ne!(current[0].nakusus[0].nakusu_id, original_id);
        assert_eq!(current[1].nakusus.len(), 1);
        assert_eq!(current[2].nakusus.len(), 1);
        assert_eq!(current[2].nakusus[0].settlement_id, "TARGET");
        assert_eq!(
            repo.fetch_by_project_id(other_project_id).await.unwrap()[0].nakusus.len(),
            1
        );
        let deleted: bool = sqlx::query_scalar("SELECT is_deleted FROM tbl_nakusu WHERE nakusu_id = ?")
            .bind(original_id as u64)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert!(deleted);

        let mut invalid = current[0].clone();
        invalid.nakusus[0].settlement_id = "other".into();
        assert!(repo.save(project_id, &invalid).await.is_err());
        invalid = current[0].clone();
        invalid.nakusus[0].project_id = other_project_id;
        assert!(repo.save(project_id, &invalid).await.is_err());

        // A database error after soft-deletion must roll back both the data and status.
        invalid = current[0].clone();
        invalid.upsider.status = ProcessStatus::Modified;
        invalid.nakusus[0].merchant = "x".repeat(201);
        assert!(repo.save(project_id, &invalid).await.is_err());
        let after_failure = repo.fetch_by_project_id(project_id).await.unwrap();
        assert_eq!(after_failure[0].upsider.status, ProcessStatus::Processed);
        assert_eq!(after_failure[0].nakusus.len(), 1);
        assert_eq!(after_failure[0].nakusus[0].merchant, "replacement");

        for query in [
            "DELETE FROM tbl_nakusu WHERE project_id IN (?, ?)",
            "DELETE FROM tbl_upsider WHERE project_id IN (?, ?)",
            "DELETE FROM tbl_project WHERE project_id IN (?, ?)",
        ] {
            sqlx::query(query)
                .bind(project_id)
                .bind(other_project_id)
                .execute(&pool)
                .await
                .unwrap();
        }
    }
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

    /// Stores one Upsider row and its complete Nakusu set in one transaction.
    /// Upsider: only `receipt_file_names`, `locked` and `process_status` are written;
    /// CSV columns come from import. A PROCESSED status sent with a receipt list that
    /// differs from the stored one becomes MODIFIED.
    /// Nakusu: every stored row of the settlement is soft-deleted and `record.nakusus`
    /// is inserted as the new set (their `nakusu_id` is ignored).
    pub async fn save(&self, project_id: i32, record: &UpsiderNakusuMap) -> Result<(), AppErr> {
        let upsider = &record.upsider;
        if upsider.project_id != project_id
            || record.nakusus.iter().any(|n| {
                n.project_id != project_id || n.settlement_id != upsider.settlement_id
            })
        {
            return Err(AppErr::with_http_status(
                "Project ID or settlement ID mismatch",
                400,
            ));
        }
        if upsider.settlement_id.is_empty() && !record.nakusus.is_empty() {
            return Err(AppErr::with_http_status(
                "Nakusu rows need a settlement ID",
                400,
            ));
        }

        let mut transaction = self.pool.begin().await?;
        let stored: Option<Upsider> = sqlx::query_as(concat!(
            "SELECT * FROM ",
            upsider_table!(),
            " WHERE upsider_id = ? AND project_id = ? AND is_deleted = FALSE FOR UPDATE",
        ))
        .bind(upsider.upsider_id as u64)
        .bind(project_id)
        .fetch_optional(&mut *transaction)
        .await?;
        let stored =
            stored.ok_or_else(|| AppErr::with_http_status("Upsider row not found", 404))?;
        if stored.settlement_id != upsider.settlement_id {
            return Err(AppErr::with_http_status("Settlement ID was changed", 409));
        }

        let file_names = encode_receipt_file_names(&upsider.receipt_file_names)?;
        sqlx::query(concat!(
            "UPDATE ",
            upsider_table!(),
            r#" SET
                process_status = CASE
                    WHEN ? = 'PROCESSED' AND receipt_file_names <> CAST(? AS JSON)
                    THEN 'MODIFIED' ELSE ? END,
                receipt_file_names = CAST(? AS JSON),
                locked = ?
            WHERE upsider_id = ?"#,
        ))
        .bind(upsider.status.as_str())
        .bind(&file_names)
        .bind(upsider.status.as_str())
        .bind(&file_names)
        .bind(upsider.locked)
        .bind(upsider.upsider_id as u64)
        .execute(&mut *transaction)
        .await?;

        if !upsider.settlement_id.is_empty() {
            sqlx::query(concat!(
                "UPDATE ",
                nakusu_table!(),
                " SET is_deleted = TRUE WHERE is_deleted = FALSE AND project_id = ? AND BINARY settlement_id = BINARY ?",
            ))
            .bind(project_id)
            .bind(&upsider.settlement_id)
            .execute(&mut *transaction)
            .await?;
        }
        for nakusu in &record.nakusus {
            insert_nakusu(&mut *transaction, nakusu).await?;
        }

        transaction.commit().await?;
        Ok(())
    }
}
