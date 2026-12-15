use tracing::debug;

use crate::help::{env::AppEnv, err::AppErr};

pub static ENV_DB_URL:&str = "DB_URL";
pub static ENV_SERVER_PORT:&str = "SERVER_PORT";
pub static ENV_SERVER_HOST:&str = "SERVER_HOST";

pub const ENV_ACCOUNT_API_TOKEN: &str = "ACCOUNT_API_TOKEN";

pub const ENV_AWS_REGION: &str = "AWS_REGION";
pub const ENV_BUCKET_PATH: &str = "BUCKET_PATH";
pub const ENV_AWS_ACCESS_KEY_ID: &str = "AWS_ACCESS_KEY_ID";
pub const ENV_AWS_SECRET_ACCESS_KEY: &str = "AWS_SECRET_ACCESS_KEY";

pub fn validate_env_state() -> Result<(), AppErr> {
    let r:String = AppEnv::get(ENV_DB_URL)?;
    debug!("ENV_DB_URL: {}", r);
    let r:i32 = AppEnv::get(ENV_SERVER_PORT)?;
    debug!("ENV_SERVER_PORT: {}", r);
    let r:String = AppEnv::get(ENV_SERVER_HOST)?;
    debug!("ENV_SERVER_HOST: {}", r);
    let _: String = AppEnv::get(ENV_ACCOUNT_API_TOKEN)?;
    tracing::trace!("ENV_ACCOUNT_API_TOKEN: {ENV_ACCOUNT_API_TOKEN}");
    Ok(())
}

pub fn get_host() -> Result<String, AppErr> {
    let host: String = AppEnv::get_default(ENV_SERVER_HOST, "0.0.0.0:5001".to_string());
    let port: i32 =  AppEnv::get(ENV_SERVER_PORT)?;
    Ok(format!("{host}:{port}"))
}

pub const CREDIT_RECEIPTS_DIR: &str = "credit_receipts";
pub const CASH_RECEIPTS_DIR: &str = "credit_receipts";