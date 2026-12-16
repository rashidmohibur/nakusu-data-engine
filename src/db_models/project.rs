use nakusu_common::project::{Project, ProjectDetails};
use sqlx::{ MySql, MySqlPool, mysql::MySqlArguments, query::Query};

use crate::help::err::AppErr;

macro_rules! table_name {
    () => {
        "tbl_project"
    };
}

macro_rules! project_data_assignments {
    () => {
        "project_name = ?, target_month = ?, project_directory = ?,
        project_close_date = ?, is_test_project = ?, is_deleted = ? "
    };
}

macro_rules! select {
    () => {
        concat!("SELECT project_id, project_name, target_month, project_directory,
                    project_close_date, is_test_project, is_deleted FROM ", table_name!())
    };
}

fn bind_project_data<'q>(
    query: Query<'q, MySql, MySqlArguments>,
    project: &'q Project,
) -> Query<'q, MySql, MySqlArguments> {
    query
        .bind(&project.project_name)
        .bind(&project.target_month)
        .bind(&project.project_directory)
        .bind(project.project_close_date)
        .bind(project.is_test_project)
        .bind(project.is_deleted)
}

pub struct ProjectRepo<'a> {
    pool: &'a MySqlPool,
}

impl<'a> ProjectRepo<'a> {
    pub fn new(pool: &'a MySqlPool) -> Self {
        Self { pool }
    }

    pub async fn fetch_all(&self) -> Result<Vec<Project>, AppErr> {
        Ok(sqlx::query_as(concat!(select!(), " WHERE is_deleted = FALSE ORDER BY project_id"))
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn fetch_by_id(&self, id: i32) -> Result<Option<Project>, AppErr> {
        Ok(sqlx::query_as(concat!(select!(), " WHERE project_id = ? AND is_deleted = FALSE"))
        .bind(id)
        .fetch_optional(self.pool)
        .await?)
    }

    pub async fn fetch_details(&self, id: i32) -> Result<Option<ProjectDetails>, AppErr> {
        Ok(sqlx::query_as(
            "SELECT project_id, project_name, target_month, project_directory,
                    project_close_date, is_test_project, is_deleted,
                    CASE WHEN project_close_date IS NOT NULL AND project_close_date <= CURDATE()
                         THEN 'closed' ELSE 'open' END AS status
             FROM tbl_project
             WHERE project_id = ? AND is_deleted = FALSE",
        )
        .bind(id)
        .fetch_optional(self.pool)
        .await?)
    }

    pub async fn insert(&self, project: &Project) -> Result<i32, AppErr> {
        let query = sqlx::query(concat!(
            "INSERT INTO tbl_project SET ",
            project_data_assignments!()
        ));
        let result = bind_project_data(query, project).execute(self.pool).await?;
        i32::try_from(result.last_insert_id())
            .map_err(|err| AppErr::new(format!("Invalid generated project ID: {err}")))
    }

    pub async fn update(&self, id: i32, project: &Project) -> Result<bool, AppErr> {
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