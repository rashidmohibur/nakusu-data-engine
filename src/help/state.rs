use std::{fmt::{self, Display}, sync::Arc};
use sqlx::{mysql::MySqlConnectOptions, MySqlPool};
use tokio::sync::OnceCell;

use crate::help::{env::AppEnv, err::AppErr};


#[derive(Clone)]
pub struct AppState {
    app_name: String,
    app_version: String,
    pub pool: Arc<OnceCell<MySqlPool>>,
}

impl AppState {
    pub fn new() -> AppState {
        AppState {
            app_name:  "nakusu-data-engine".to_string(), 
            app_version: "v.0.0.1".to_string(),
            pool: Arc::new(OnceCell::new()),
        }
    }

    pub async fn pool(&self) -> Result<&MySqlPool, AppErr> {
        let db_url: String = AppEnv::get("DB_URL")?;
        Ok(self.pool
            .get_or_try_init(|| async {
                let options = db_url
                    .parse::<MySqlConnectOptions>()?
                    // sqlx otherwise sends `SET time_zone='+00:00'` on connect;
                    // MySQL's own settings (see sql/ds.sql) decide the time zone instead.
                    .timezone(None)
                    // Fixed client/connection/result charset, independent of server defaults.
                    .charset("utf8mb4")
                    .collation("utf8mb4_unicode_ci");
                MySqlPool::connect_with(options).await
            })
            .await?)
    }
}

impl Display for AppState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}", self.app_name, self.app_version)
    }
}
