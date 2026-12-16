-- Apply once to an existing database. For a new database, ds.sql already includes this table.
CREATE TABLE tbl_cash_file (
    cash_file_id BIGINT UNSIGNED NOT NULL AUTO_INCREMENT PRIMARY KEY,
    project_id INT NOT NULL,
    -- NFC-normalized; binary collation so only identical names count as duplicates.
    file_name VARCHAR(255) CHARACTER SET utf8mb4 COLLATE utf8mb4_bin NOT NULL,
    -- Unique per row (`<cash_file_id>_<file_name>`), so a re-upload never touches a soft-deleted object.
    s3_key VARCHAR(1000) NOT NULL DEFAULT '',
    file_size BIGINT NOT NULL DEFAULT 0,
    content_type VARCHAR(100) NOT NULL DEFAULT '',
    upload_date DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    process_status ENUM('UNPROCESSED', 'PROCESSED', 'MODIFIED') NOT NULL DEFAULT 'UNPROCESSED',
    uploaded_by VARCHAR(200) NULL DEFAULT NULL,
    remark VARCHAR(1000) NOT NULL DEFAULT '',
    -- Files are never physically deleted: rows are flagged and the S3 object is kept.
    is_deleted BOOLEAN NOT NULL DEFAULT FALSE,
    deleted_at DATETIME NULL DEFAULT NULL,
    -- NULL for deleted rows so the unique key only applies to active files.
    active_key TINYINT AS (IF(is_deleted = FALSE, 1, NULL)) VIRTUAL,
    UNIQUE KEY uk_cash_file_project_name (project_id, file_name, active_key)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;
