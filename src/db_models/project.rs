use nakusu_common::project::{Project, ProjectData, ProjectDetails};
use sqlx::{ MySql, MySqlPool, mysql::MySqlArguments, query::Query};

use crate::help::err::AppErr;

macro_rules! project_data_assignments {
    () => {
        "project_name = ?, target_month = ?, project_directory = ?,
        project_close_date = ?, is_test_project = ?"
    };
}

fn bind_project_data<'q>(
    query: Query<'q, MySql, MySqlArguments>,
    project: &'q ProjectData,
) -> Query<'q, MySql, MySqlArguments> {
    query
        .bind(&project.project_name)
        .bind(&project.target_month)
        .bind(&project.project_directory)
        .bind(project.project_close_date)
        .bind(project.is_test_project)
}

pub struct ProjectRepo<'a> {
    pool: &'a MySqlPool,
}

impl<'a> ProjectRepo<'a> {
    pub fn new(pool: &'a MySqlPool) -> Self {
        Self { pool }
    }

    pub async fn fetch_all(&self) -> Result<Vec<Project>, AppErr> {
        Ok(sqlx::query_as(
            "SELECT project_id, project_name, target_month, project_directory,
                    project_close_date, is_test_project
             FROM tbl_project
             WHERE is_deleted = FALSE
             ORDER BY project_id",
        )
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn fetch_by_id(&self, id: i32) -> Result<Option<Project>, AppErr> {
        Ok(sqlx::query_as(
            "SELECT project_id, project_name, target_month, project_directory,
                    project_close_date, is_test_project
             FROM tbl_project
             WHERE project_id = ? AND is_deleted = FALSE",
        )
        .bind(id)
        .fetch_optional(self.pool)
        .await?)
    }

    pub async fn fetch_details(&self, id: i32) -> Result<Option<ProjectDetails>, AppErr> {
        Ok(sqlx::query_as(
            "SELECT project_id, project_name, target_month, project_directory,
                    project_close_date, is_test_project,
                    CASE WHEN project_close_date IS NOT NULL AND project_close_date <= CURDATE()
                         THEN 'closed' ELSE 'open' END AS status
             FROM tbl_project
             WHERE project_id = ? AND is_deleted = FALSE",
        )
        .bind(id)
        .fetch_optional(self.pool)
        .await?)
    }

    pub async fn insert(&self, project: &ProjectData) -> Result<i32, AppErr> {
        let query = sqlx::query(concat!(
            "INSERT INTO tbl_project SET ",
            project_data_assignments!()
        ));
        let result = bind_project_data(query, project).execute(self.pool).await?;
        i32::try_from(result.last_insert_id())
            .map_err(|err| AppErr::new(format!("Invalid generated project ID: {err}")))
    }

    pub async fn update(&self, id: i32, project: &ProjectData) -> Result<bool, AppErr> {
        let query = sqlx::query(concat!(
            "UPDATE tbl_project SET ",
            project_data_assignments!(),
            " WHERE project_id = ? AND is_deleted = FALSE",
        ));
        let result = bind_project_data(query, project)
            .bind(id)
            .execute(self.pool)
            .await?;
        Ok(result.rows_affected() != 0)
    }

    pub async fn delete(&self, id: i32) -> Result<bool, AppErr> {
        let result = sqlx::query(
            "UPDATE tbl_project SET is_deleted = TRUE WHERE project_id = ? AND is_deleted = FALSE",
        )
        .bind(id)
        .execute(self.pool)
        .await?;
        Ok(result.rows_affected() != 0)
    }
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

use super::*;

    /// Requires a test MySQL with `sql/ds.sql` applied and `TEST_DB_URL` set.
    #[tokio::test]
    #[ignore]
    async fn lists_open_and_closed_projects_but_not_deleted_projects() {
        let pool = MySqlPool::connect(&std::env::var("TEST_DB_URL").unwrap())
            .await
            .unwrap();
        let repo = ProjectRepo::new(&pool);
        let mut data = ProjectData {
            project_name: "List test".into(),
            target_month: "2026-10".into(),
            project_directory: "2026-10".into(),
            project_close_date: None,
            is_test_project: true,
        };
        let open = repo.insert(&data).await.unwrap();
        let closed = repo.insert(&data).await.unwrap();
        let deleted = repo.insert(&data).await.unwrap();
        let close_date = NaiveDate::from_ymd_opt(2026, 11, 5).unwrap();
        data.project_close_date = Some(close_date);
        assert!(repo.update(closed, &data).await.unwrap());
        assert!(repo.delete(deleted).await.unwrap());

        let projects = repo.fetch_all().await.unwrap();
        let listed: Vec<_> = projects
            .into_iter()
            .filter(|p| [open, closed, deleted].contains(&p.project_id))
            .map(|p| (p.project_id, p.data.project_close_date))
            .collect();
        assert_eq!(listed, [(open, None), (closed, Some(close_date))]);
    }
}
