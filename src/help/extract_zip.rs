use std::io::{Cursor, Read};

use crate::help::err::AppErr;

pub fn extract_single_file_from_zip_bytes(
    zip_bytes: &[u8],
    max_bytes: usize,
) -> Result<Vec<u8>, AppErr> {
    let mut archive = zip::ZipArchive::new(Cursor::new(zip_bytes))
        .map_err(|e| AppErr::with_http_status(format!("Zipファイルを読み込めません: {e}"), 400))?;

    let mut index = None;
    for i in 0..archive.len() {
        let entry = archive.by_index(i).map_err(|e| {
            AppErr::with_http_status(format!("Zipエントリを読み込めません: {e}"), 400)
        })?;
        if !entry.is_dir() && index.replace(i).is_some() {
            return Err(AppErr::with_http_status(
                "Zipファイルには1つのファイルのみ含まれている必要があります",
                400,
            ));
        }
    }

    let index = index
        .ok_or_else(|| AppErr::with_http_status("Zipファイルにファイルが含まれていません", 400))?;
    let file = archive
        .by_index(index)
        .map_err(|e| AppErr::with_http_status(format!("Zipエントリを読み込めません: {e}"), 400))?;
    let too_large = || {
        AppErr::with_http_status(
            format!("展開後のファイルが大きすぎます（最大{max_bytes}バイト）"),
            413,
        )
    };
    if file.size() > max_bytes as u64 {
        return Err(too_large());
    }

    let mut buffer = Vec::new();
    file.take(max_bytes as u64 + 1)
        .read_to_end(&mut buffer)
        .map_err(|e| {
            AppErr::with_http_status(format!("Zipファイルの展開に失敗しました: {e}"), 400)
        })?;
    if buffer.len() > max_bytes {
        return Err(too_large());
    }
    Ok(buffer)
}


/// Treats the upload as a ZIP if its name ends in `.zip` or its bytes start with a ZIP signature.
pub fn is_zip_file(file_name: Option<&str>, bytes: &[u8]) -> bool {
    let zip_name = file_name
        .and_then(|name| name.rsplit_once('.'))
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("zip"));
    zip_name
        || matches!(
            bytes.get(..4),
            Some(b"PK\x03\x04" | b"PK\x05\x06" | b"PK\x07\x08")
        )
}


#[cfg(test)]
mod tests {
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    use super::*;

    fn zip(files: &[&str]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        writer
            .add_directory("folder/", SimpleFileOptions::default())
            .unwrap();
        for name in files {
            writer
                .start_file(*name, SimpleFileOptions::default())
                .unwrap();
            writer.write_all(b"csv").unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn only_extracts_one_file_within_the_limit() {
        let single = zip(&["folder/export.csv"]);
        assert_eq!(
            extract_single_file_from_zip_bytes(&single, 3).unwrap(),
            b"csv"
        );
        assert!(extract_single_file_from_zip_bytes(&single, 2).is_err());
        assert!(extract_single_file_from_zip_bytes(&zip(&[]), 3).is_err());
        assert!(extract_single_file_from_zip_bytes(&zip(&["a", "b"]), 3).is_err());
    }
}
