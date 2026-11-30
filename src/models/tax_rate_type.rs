use crate::help::err::AppErr;
use serde::{Deserialize, Serialize};
use sqlx::{
    error::BoxDynError,
    mysql::{MySqlTypeInfo, MySqlValueRef},
    Decode, MySql, Type,
};

#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub enum TaxRateType {
    #[serde(rename = "10%")]
    TenPercent,
    #[serde(rename = "8%")]
    EightPercent,
    #[serde(rename = "0%")]
    ZeroPercent,
    #[serde(rename = "UNKNOWN")]
    #[default]
    Unknown,
}

impl TaxRateType {
    pub fn to_value(&self) -> Option<i32> {
        match self {
            TaxRateType::TenPercent => Some(10),
            TaxRateType::EightPercent => Some(8),
            TaxRateType::ZeroPercent => Some(0),
            TaxRateType::Unknown => None,
        }
    }
}

impl TaxRateType {
    pub fn from_str(s: &str) -> Self {
        let s = s.trim().to_lowercase();
        match s.as_str() {
            "10%" | "10_percent" | "tax_10_percent" => TaxRateType::TenPercent,
            "8%" | "8_percent" | "tax_8_percent" => TaxRateType::EightPercent,
            "0%" | "0_percent" | "tax_0_percent" | "tax_free" => TaxRateType::ZeroPercent,
            _ => TaxRateType::Unknown,
        }
    }

    pub fn as_str(&self) -> &str {
        match self {
            TaxRateType::TenPercent => "10%",
            TaxRateType::EightPercent => "8%",
            TaxRateType::ZeroPercent => "0%",
            TaxRateType::Unknown => "UNKNOWN",
        }
    }

    pub fn from(rate: f64) -> TaxRateType {
        if (rate - 10.0).abs() < 0.01 {
            TaxRateType::TenPercent
        } else if (rate - 8.0).abs() < 0.01 {
            TaxRateType::EightPercent
        } else if rate.abs() < 0.01 {
            TaxRateType::ZeroPercent
        } else {
            TaxRateType::Unknown
        }
    }
}

impl Serialize for TaxRateType {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

impl TryFrom<String> for TaxRateType {
    type Error = AppErr;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        [
            TaxRateType::TenPercent,
            TaxRateType::EightPercent,
            TaxRateType::ZeroPercent,
            TaxRateType::Unknown,
        ]
        .into_iter()
        .find(|t| t.as_str() == value)
        .ok_or_else(|| AppErr::new(format!("Invalid tax rate: {value:?}")))
    }
}

/// Decodes straight from the MySQL ENUM, so `Option<TaxRateType>` maps NULL to `None`.
impl Type<MySql> for TaxRateType {
    fn type_info() -> MySqlTypeInfo {
        <str as Type<MySql>>::type_info()
    }

    fn compatible(ty: &MySqlTypeInfo) -> bool {
        <str as Type<MySql>>::compatible(ty)
    }
}

impl<'r> Decode<'r, MySql> for TaxRateType {
    fn decode(value: MySqlValueRef<'r>) -> Result<Self, BoxDynError> {
        let s = <&str as Decode<MySql>>::decode(value)?;
        Ok(Self::try_from(s.to_owned())?)
    }
}
