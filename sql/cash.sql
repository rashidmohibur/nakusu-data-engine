-- Apply once to an existing database. For a new database, ds.sql already includes this table.
CREATE TABLE tbl_cash (
    cash_id BIGINT UNSIGNED NOT NULL AUTO_INCREMENT PRIMARY KEY,
    project_id INT NOT NULL,
    -- The 立替 receipt (tbl_cash_file) the row was read from.
    cash_file_id BIGINT UNSIGNED NOT NULL,
    row_index INT NOT NULL DEFAULT 0,
    -- Original: the whole receipt. TenPercent/EightPercent/ZeroPercent: per-rate rows of a multi-rate receipt.
    record_type ENUM('Original', 'TenPercent', 'EightPercent', 'ZeroPercent') NOT NULL DEFAULT 'Original',
    employee VARCHAR(200) NOT NULL DEFAULT '',
    email VARCHAR(200) NOT NULL DEFAULT '',
    group_name VARCHAR(200) NOT NULL DEFAULT '',
    transaction_date DATE NULL,
    merchant VARCHAR(200) NOT NULL DEFAULT '',
    amount INT NULL,
    summary TEXT,
    account VARCHAR(200) NOT NULL DEFAULT '',
    sub_account VARCHAR(200) NOT NULL DEFAULT '',
    approval_number VARCHAR(20) NOT NULL DEFAULT '',
    -- No tax amount column: OBC calculates it from the rate.
    tax_rate ENUM('10%', '8%', '0%', 'UNKNOWN') NOT NULL DEFAULT 'UNKNOWN',
    tax_rate_percent DOUBLE NULL,
    registration_number VARCHAR(14) NOT NULL DEFAULT '',
    memo TEXT,
    category VARCHAR(200) NOT NULL DEFAULT '',
    user_name VARCHAR(200) NOT NULL DEFAULT '',
    is_prepaid BOOLEAN NOT NULL DEFAULT FALSE,
    use_date DATE NULL,
    service_type VARCHAR(200) NULL,
    currency VARCHAR(10) NULL,
    receipt_language VARCHAR(20) NULL,
    -- Replaced rows are flagged, never removed.
    is_deleted BOOLEAN NOT NULL DEFAULT FALSE,
    KEY ix_cash_project_file (project_id, cash_file_id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;
