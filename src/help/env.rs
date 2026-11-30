use std::env;

use crate::help::err::AppErr;



pub struct AppEnv;

pub trait FromEnv: Sized {
    fn from_env_str(raw: String) -> Result<Self, AppErr>;
}

impl FromEnv for String {
    fn from_env_str(raw: String) -> Result<Self, AppErr> {
        Ok(raw)
    }
}

impl FromEnv for i32 {
    fn from_env_str(raw: String) -> Result<Self, AppErr> {
        raw.parse::<i32>().map_err(|err| AppErr::new(err.to_string()))
    }
}

impl FromEnv for i64 {
    fn from_env_str(raw: String) -> Result<Self, AppErr> {
        raw.parse::<i64>().map_err(|err| AppErr::new(err.to_string()))
    }
}

impl AppEnv {
    pub fn get<T: FromEnv>(key: impl Into<String>) -> Result<T, AppErr> {
        let key = key.into();
        let raw = match env::var(&key) {
            Ok(v) => v,
            Err(_) => return Err(AppErr::new(format!("Unable to get {}", key))),
        };
        T::from_env_str(raw.clone())
            .map_err(|err| AppErr::new(format!("Invalid value for {key} ({raw:?}): {err}")))
    }

    pub fn get_default<T: FromEnv>(key: impl Into<String>, def: T) -> T {
        let key = key.into();
        let raw = match env::var(&key) {
            Ok(v) => v,
            Err(_) => "".to_string(),
        };
         T::from_env_str(raw.clone()).unwrap_or(def)
    }
}

