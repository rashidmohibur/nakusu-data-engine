use std::collections::HashMap;

use chrono::{NaiveDate, NaiveDateTime};
use nakusu_common::{
    ProcessStatus, Upsider,
    upsider::{UpsiderReceiptRemapChange, UpsiderReceiptRemapResult},
};
use unicode_normalization::UnicodeNormalization;

#[derive(PartialEq, Eq, Hash)]
struct ReceiptKey {
    card_name: String,
    date: NaiveDate,
    amount: i32,
}

fn normalize_label(label: &str) -> String {
    label
        .split(|c: char| c == '-' || c.is_whitespace())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .nfc()
        .collect()
}

fn parse_file_name(file_name: &str) -> Option<(ReceiptKey, String)> {
    let (card_name, rest) = file_name.split_once("__")?;
    let (date, rest) = rest.split_once("__")?;
    let (merchant, amount) = rest.rsplit_once("__")?;
    let amount = match amount.split_once('.') {
        Some((amount, ext))
            if ["jpg", "jpeg", "png", "gif", "webp", "pdf", "heic"]
                .iter()
                .any(|supported| ext.eq_ignore_ascii_case(supported)) =>
        {
            amount
        }
        Some(_) => return None,
        None => amount,
    };
    let date = NaiveDateTime::parse_from_str(date, "%Y-%m-%d-%H-%M-%S")
        .map(|time| time.date())
        .or_else(|_| NaiveDate::parse_from_str(date, "%Y-%m-%d"))
        .ok()?;
    let card_name = normalize_label(card_name);
    if card_name.is_empty() {
        return None;
    }
    Some((
        ReceiptKey {
            card_name,
            date,
            amount: amount.parse().ok()?,
        },
        normalize_label(merchant).to_lowercase(),
    ))
}

/// Computes new links from scratch. Rows must be in CSV order, then by UPSIDER ID.
pub(crate) fn plan_receipt_remap(
    project_id: i32,
    rows: &[Upsider],
    mut file_names: Vec<String>,
) -> UpsiderReceiptRemapResult {
    let mut candidates = HashMap::<ReceiptKey, Vec<(usize, String)>>::new();
    for (index, row) in rows.iter().enumerate() {
        let Ok(date) =
            NaiveDate::parse_from_str(&row.transaction_date.trim().replace('/', "-"), "%Y-%m-%d")
        else {
            continue;
        };
        let Some(amount) = row.withdrawal_amount else {
            continue;
        };
        candidates
            .entry(ReceiptKey {
                card_name: normalize_label(&row.card_name),
                date,
                amount,
            })
            .or_default()
            .push((index, normalize_label(&row.merchant).to_lowercase()));
    }

    file_names.sort_unstable();
    file_names.dedup();
    let total = file_names.len();
    let mut assigned = vec![None; rows.len()];
    let mut fallback = Vec::new();
    for file_name in file_names {
        let Some((key, merchant)) = parse_file_name(&file_name) else {
            continue;
        };
        let Some(rows) = candidates.get(&key) else {
            continue;
        };
        if let Some(&(index, _)) = rows
            .iter()
            .find(|(index, label)| assigned[*index].is_none() && *label == merchant)
        {
            assigned[index] = Some(file_name);
        } else {
            fallback.push((rows, file_name));
        }
    }
    // Try exact merchant matches for all files before filling the remaining rows.
    for (rows, file_name) in fallback {
        if let Some(&(index, _)) = rows.iter().find(|(index, _)| assigned[*index].is_none()) {
            assigned[index] = Some(file_name);
        }
    }

    let matched = assigned.iter().flatten().count();
    let changes = rows
        .iter()
        .zip(assigned)
        .filter_map(|(row, file_name)| {
            let receipt_file_names: Vec<_> = file_name.into_iter().collect();
            (row.receipt_file_names != receipt_file_names).then(|| UpsiderReceiptRemapChange {
                upsider_id: row.upsider_id,
                row_index: row.row_index,
                previous_receipt_file_names: row.receipt_file_names.clone(),
                receipt_file_names,
                status: match row.status {
                    ProcessStatus::Processed => ProcessStatus::Modified,
                    status => status,
                },
            })
        })
        .collect();
    UpsiderReceiptRemapResult {
        project_id,
        total,
        matched,
        changes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::help::upsider_csv::parse_rows;

    fn rows(entries: &[(&str, &str)]) -> Vec<Upsider> {
        let mut csv = format!("{}\n", ["header"; 26].join(","));
        for (index, (merchant, amount)) in entries.iter().enumerate() {
            let settlement_id = format!("settlement-{index}");
            let mut fields = [""; 26];
            fields[0] = "2026/11/01";
            fields[1] = merchant;
            fields[2] = &settlement_id;
            fields[4] = amount;
            fields[9] = "ガナ　テスト";
            fields[11] = "Not the card name";
            csv.push_str(&fields.join(","));
            csv.push('\n');
        }
        parse_rows(csv.as_bytes(), 4).unwrap()
    }

    #[test]
    fn prefers_merchant_matches_before_filling_remaining_rows_and_preserves_the_s3_name() {
        let rows = rows(&[("ガーデン 北", "1500"), ("Another shop", "1500")]);
        let fallback = "カ\u{3099}ナ-テスト__2026-11-01-10-00-01__Different-Shop__1500";
        let exact = "カ\u{3099}ナ-テスト__2026-11-01-10-00-02__カ\u{3099}ーデン-北__1500.PDF";
        let extra = "ガナ-テスト__2026-11-01-10-00-03__Different-Shop__1500.png";

        let result =
            plan_receipt_remap(4, &rows, [extra, exact, fallback].map(String::from).into());
        assert_eq!((result.total, result.matched), (3, 2));
        let [first, second] = result.changes.as_slice() else {
            panic!("Expected two changed rows");
        };
        assert_eq!(first.row_index, 1);
        assert_eq!(first.receipt_file_names, [exact]);
        assert_eq!(second.row_index, 2);
        assert_eq!(second.receipt_file_names, [fallback]);
    }

    #[test]
    fn malformed_receipts_do_not_match_zero_or_missing_amounts() {
        let rows = rows(&[("Shop", ""), ("Shop", "0")]);
        let files = [
            "ガナ-テスト__2026-11-01-10-00-00__Shop__bad.pdf",
            "ガナ-テスト__2026-11-31-10-00-00__Shop__0.pdf",
            "ガナ-テスト__2026-11-01-99-00-00__Shop__0.pdf",
            "ガナ-テスト__2026-11-01-10-00-00__Shop__0.txt",
            "ガナ-テスト__2026-11-01-10-00-00__Shop__1.pdf",
        ];
        let result = plan_receipt_remap(4, &rows, files.map(String::from).into());
        assert_eq!((result.total, result.matched), (files.len(), 0));
        assert!(result.changes.is_empty());

        let zero = "ガナ-テスト__2026-11-01-10-00-00__Shop__0.pdf";
        let result = plan_receipt_remap(4, &rows, vec![zero.into()]);
        assert_eq!(result.changes.len(), 1);
        assert_eq!(result.changes[0].row_index, 2);
        assert_eq!(result.changes[0].receipt_file_names, [zero]);
    }
}
