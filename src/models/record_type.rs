use crate::help::err::AppErr;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum RecordType {
    #[default]
    Original,
    TenPercent,
    EightPercent,
    ZeroPercent,
}

impl RecordType {
    /// Value stored in the `record_type` column (same as the serde name).
    pub fn as_str(&self) -> &'static str {
        match self {
            RecordType::Original => "Original",
            RecordType::TenPercent => "TenPercent",
            RecordType::EightPercent => "EightPercent",
            RecordType::ZeroPercent => "ZeroPercent",
        }
    }
}

impl TryFrom<String> for RecordType {
    type Error = AppErr;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        [
            RecordType::Original,
            RecordType::TenPercent,
            RecordType::EightPercent,
            RecordType::ZeroPercent,
        ]
        .into_iter()
        .find(|t| t.as_str() == value)
        .ok_or_else(|| AppErr::new(format!("Invalid record type: {value:?}")))
    }
}
