use std::{borrow::Cow, str::FromStr};

use encoding_rs::SHIFT_JIS;
use nakusu_common::{TaxRateType, Upsider};

use crate::help::err::AppErr;

const COLUMN_COUNT: usize = 26;

pub fn parse_rows(bytes: &[u8], project_id: i32) -> Result<Vec<Upsider>, AppErr> {
    let text = if let Ok(utf8) = std::str::from_utf8(bytes) {
        Cow::Borrowed(utf8.strip_prefix('\u{feff}').unwrap_or(utf8))
    } else {
        SHIFT_JIS
            .decode_without_bom_handling_and_without_replacement(bytes)
            .ok_or_else(|| AppErr::with_http_status("CSV must be UTF-8 or Shift-JIS", 400))?
    };

    // The UPSIDER export has 26 positional columns; header names may be localized.
    let mut reader = csv::Reader::from_reader(text.as_bytes());
    let csv_error = |err: csv::Error| AppErr::with_http_status(format!("Invalid CSV: {err}"), 400);
    if reader.headers().map_err(csv_error)?.len() != COLUMN_COUNT {
        return Err(AppErr::with_http_status(
            format!("Expected a CSV header with {COLUMN_COUNT} columns"),
            400,
        ));
    }

    let rows = reader
        .records()
        .enumerate()
        .map(|(index, record)| {
            parse_row(
                &record.map_err(csv_error)?,
                project_id,
                i32::try_from(index + 1).unwrap_or(i32::MAX),
            )
        })
        .collect::<Result<Vec<_>, _>>()?;
    if rows.is_empty() {
        return Err(AppErr::with_http_status(
            "CSV contains no transaction rows",
            400,
        ));
    }
    Ok(rows)
}

fn parse_row(
    record: &csv::StringRecord,
    project_id: i32,
    row_index: i32,
) -> Result<Upsider, AppErr> {
    let field_error = |field: &str| {
        AppErr::with_http_status(
            format!("Invalid or missing {field} in CSV row {row_index}"),
            400,
        )
    };
    let required =
        |value: &str, field| optional_text(value.trim()).ok_or_else(|| field_error(field));
    let integer = |index: usize, field| {
        optional_number::<i32>(&record[index]).map_err(|_| field_error(field))
    };
    let decimal =
        |index: usize, field| optional_decimal(&record[index]).map_err(|_| field_error(field));
    let foreign_fee_tax_rate = match record[22].trim() {
        "" => None,
        value if value.eq_ignore_ascii_case("UNKNOWN") => Some(TaxRateType::Unknown),
        value => {
            let rate = optional_decimal(value.strip_suffix('%').unwrap_or(value))
                .ok()
                .flatten()
                .ok_or_else(|| field_error("foreign_fee_tax_rate"))?;
            Some(TaxRateType::from(rate))
        }
    };
    let registration_check_result = match record[25].trim() {
        "" => None,
        "1" | "true" | "TRUE" => Some(true),
        "0" | "false" | "FALSE" => Some(false),
        _ => return Err(field_error("registration_check_result")),
    };

    Ok(Upsider {
        upsider_id: 0,
        project_id,
        row_index,
        transaction_date: required(&record[0], "transaction_date")?,
        merchant: record[1].to_owned(),
        settlement_id: required(&record[2], "settlement_id")?,
        url: record[3].to_owned(),
        withdrawal_amount: integer(4, "withdrawal_amount")?,
        deposit_amount: integer(5, "deposit_amount")?,
        currency: record[6].to_owned(),
        foreign_currency_amount: decimal(7, "foreign_currency_amount")?,
        exchange_rate: decimal(8, "exchange_rate")?,
        card_name: record[9].to_owned(),
        group_name: record[10].to_owned(),
        cardholder_name: record[11].to_owned(),
        debit_account: record[12].to_owned(),
        debit_tax_class: record[13].to_owned(),
        credit_account: record[14].to_owned(),
        credit_tax_class: record[15].to_owned(),
        application_id: record[16].to_owned(),
        application_status: record[17].to_owned(),
        memo: optional_text(&record[18]),
        remarks: optional_text(&record[19]),
        receipt_count: integer(20, "receipt_count")?,
        foreign_fee_incl_tax: decimal(21, "foreign_fee_incl_tax")?,
        foreign_fee_tax_rate,
        registered_business_name: optional_text(&record[23]),
        registration_number: optional_text(&record[24]),
        registration_check_result,
        receipt_file_names: Vec::new(),
        status: Default::default(),
        locked: false,
        is_deleted: false,
    })
}

fn optional_text(value: &str) -> Option<String> {
    (!value.is_empty()).then(|| value.to_owned())
}

fn optional_number<T: FromStr>(value: &str) -> Result<Option<T>, T::Err> {
    let value = value.trim();
    if value.is_empty() {
        Ok(None)
    } else {
        value.replace(',', "").parse().map(Some)
    }
}

fn optional_decimal(value: &str) -> Result<Option<f64>, ()> {
    let value = optional_number::<f64>(value).map_err(|_| ())?;
    if value.is_none_or(f64::is_finite) {
        Ok(value)
    } else {
        Err(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn csv(withdrawal: &str) -> String {
        let mut row = [""; COLUMN_COUNT];
        row[0] = "2026-12-01";
        row[1] = "\"日本商店, 東京\"";
        row[2] = "settlement-1";
        row[4] = withdrawal;
        row[6] = "JPY";
        row[18] = "\"first line\nsecond line\"";
        row[22] = "10%";
        row[25] = "1";
        format!(
            "{}\n{}\n",
            ["header"; COLUMN_COUNT].join(","),
            row.join(",")
        )
    }

    #[test]
    fn reads_utf8_and_shift_jis_with_quoted_fields() {
        let text = csv("\"1,234\"");
        let utf8_bom = format!("\u{feff}{text}");
        let (shift_jis, _, had_errors) = SHIFT_JIS.encode(&text);
        assert!(!had_errors);
        for bytes in [utf8_bom.as_bytes(), shift_jis.as_ref()] {
            let rows = parse_rows(bytes, 7).unwrap();
            assert_eq!(rows.len(), 1);
            let row = &rows[0];
            assert_eq!((row.project_id, row.row_index), (7, 1));
            assert_eq!(row.merchant, "日本商店, 東京");
            assert_eq!(row.withdrawal_amount, Some(1234));
            assert_eq!(row.deposit_amount, None);
            assert_eq!(row.memo.as_deref(), Some("first line\nsecond line"));
            assert_eq!(row.foreign_fee_tax_rate, Some(TaxRateType::TenPercent));
            assert_eq!(row.registration_check_result, Some(true));
        }
    }

    #[test]
    fn rejects_bad_values_and_wrong_column_counts() {
        let bad_amount = parse_rows(csv("not-a-number").as_bytes(), 7).unwrap_err();
        assert!(
            bad_amount
                .to_string()
                .contains("withdrawal_amount in CSV row 1")
        );
        let wrong_width = format!("{}missing,columns\n", csv("100"));
        assert!(parse_rows(wrong_width.as_bytes(), 7).is_err());
        assert!(parse_rows(&[0x82], 7).is_err());
    }
}
