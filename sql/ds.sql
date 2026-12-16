-- Run against the target database (the one in DB_URL) as a user with SYSTEM_VARIABLES_ADMIN.
-- Database is the source of truth: tables inherit utf8mb4 + Japanese collation
-- (accent/case sensitive: ハ≠バ≠パ, A≠a), and the server runs in JST.
SET NAMES utf8mb4 COLLATE utf8mb4_unicode_ci;
ALTER DATABASE CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci;
-- Server-wide defaults, written to mysqld-auto.cnf so they survive restarts.
-- time_zone: fixed offset (Japan has no DST), so MySQL's tz tables aren't needed.
SET PERSIST time_zone = '+09:00';
SET PERSIST character_set_server = 'utf8mb4';
SET PERSIST collation_server = 'utf8mb4_unicode_ci';
-- Applied by the server to every new connection (skipped for CONNECTION_ADMIN users such as root),
-- so clients never choose the session charset/collation.
SET PERSIST init_connect = 'SET NAMES utf8mb4 COLLATE utf8mb4_unicode_ci';
SET time_zone = '+09:00';

DROP TABLE IF EXISTS tbl_project;
CREATE TABLE tbl_project (
    project_id INT NOT NULL AUTO_INCREMENT PRIMARY KEY,
    project_name VARCHAR(200) NOT NULL DEFAULT '',
    target_month VARCHAR(16) NOT NULL DEFAULT '',
    project_directory VARCHAR(16) NOT NULL,
    project_close_date DATE DEFAULT NULL,
    is_test_project BOOLEAN NOT NULL DEFAULT FALSE,
    is_deleted BOOLEAN NOT NULL DEFAULT FALSE
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

DROP TABLE IF EXISTS tbl_upsider;
CREATE TABLE tbl_upsider (
    upsider_id BIGINT UNSIGNED NOT NULL AUTO_INCREMENT PRIMARY KEY,
    project_id INT NOT NULL,
    row_index INT NOT NULL,
    transaction_date VARCHAR(32) NOT NULL DEFAULT '',
    merchant VARCHAR(200) NOT NULL DEFAULT '',
    settlement_id VARCHAR(64) NOT NULL DEFAULT '',
    url VARCHAR(1200) NOT NULL DEFAULT '',
    withdrawal_amount INT NULL,
    deposit_amount INT NULL,
    currency VARCHAR(10) NOT NULL DEFAULT '',
    foreign_currency_amount DOUBLE NULL,
    exchange_rate DOUBLE NULL,
    card_name VARCHAR(200) NOT NULL DEFAULT '',
    group_name VARCHAR(200) NOT NULL DEFAULT '',
    cardholder_name VARCHAR(200) NOT NULL DEFAULT '',
    debit_account VARCHAR(200) NOT NULL DEFAULT '',
    debit_tax_class VARCHAR(10) NOT NULL DEFAULT '',
    credit_account VARCHAR(200) NOT NULL DEFAULT '',
    credit_tax_class VARCHAR(200) NOT NULL DEFAULT '',
    application_id VARCHAR(200) NOT NULL DEFAULT '',
    application_status VARCHAR(200) NOT NULL DEFAULT '',
    memo TEXT,
    remarks TEXT,
    receipt_count INT NULL,
    foreign_fee_incl_tax DOUBLE NULL,
    foreign_fee_tax_rate ENUM('10%', '8%', '0%', 'UNKNOWN') NULL,
    registered_business_name VARCHAR(200) NULL,
    registration_number VARCHAR(14) NULL,
    registration_check_result BOOLEAN NULL,
    receipt_file_names JSON NOT NULL DEFAULT (JSON_ARRAY()),
    process_status ENUM('UNPROCESSED', 'PROCESSED', 'MODIFIED') NOT NULL DEFAULT 'UNPROCESSED',
    locked BOOLEAN NOT NULL DEFAULT FALSE,
    is_deleted BOOLEAN NOT NULL DEFAULT FALSE,
    -- CSV re-imports upsert within a project. The leading column also indexes project lookups.
    UNIQUE KEY uk_upsider_project_date_settlement (project_id, transaction_date, settlement_id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

DROP TABLE IF EXISTS tbl_nakusu;
CREATE TABLE tbl_nakusu (
    nakusu_id BIGINT UNSIGNED NOT NULL AUTO_INCREMENT PRIMARY KEY,
    project_id INT NOT NULL,
    row_index INT NOT NULL,
    email VARCHAR(200) NOT NULL DEFAULT '',
    cardholder_name VARCHAR(200) NOT NULL DEFAULT '',
    settlement_id VARCHAR(64) NOT NULL DEFAULT '',
    transaction_date DATE DEFAULT NULL,
    merchant VARCHAR(200) NOT NULL DEFAULT '',
    url VARCHAR(1000) NOT NULL DEFAULT '',
    withdrawal_amount INT NULL,
    group_name VARCHAR(200) NOT NULL DEFAULT '',
    sub_department VARCHAR(1000) NULL,
    summary TEXT,
    account VARCHAR(200) NOT NULL DEFAULT '',
    sub_account VARCHAR(200) NOT NULL DEFAULT '',
    approval_number VARCHAR(20) NOT NULL DEFAULT '',
    tax_rate ENUM('10%', '8%', '0%', 'UNKNOWN') NOT NULL DEFAULT 'UNKNOWN',
    registration_number VARCHAR(14) NOT NULL DEFAULT '',
    memo TEXT,
    image_src VARCHAR(1000) NOT NULL DEFAULT '',
    category VARCHAR(200) NOT NULL DEFAULT '',
    record_type ENUM('Original', 'TenPercent', 'EightPercent', 'ZeroPercent') NOT NULL DEFAULT 'Original',
    user_name VARCHAR(200) NOT NULL DEFAULT '',
    is_prepaid BOOLEAN NOT NULL DEFAULT FALSE,
    use_date DATE NULL,
    service_type VARCHAR(200) NULL,
    currency VARCHAR(10) NULL,
    receipt_language VARCHAR(20) NULL,
    tax_rate_percent DOUBLE NULL,
    tax_amount INT NULL,
    is_deleted BOOLEAN NOT NULL DEFAULT FALSE,
    -- Links to tbl_upsider on (project_id, settlement_id); also indexes project lookups.
    KEY ix_nakusu_project_settlement (project_id, settlement_id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

DROP TABLE IF EXISTS tbl_email;
CREATE TABLE tbl_email (
    employee_id_auto INT NOT NULL AUTO_INCREMENT PRIMARY KEY,
    employee_id VARCHAR(20) DEFAULT NULL,
    `name` VARCHAR(200) NOT NULL DEFAULT '' UNIQUE,
    `email` VARCHAR(200) NOT NULL DEFAULT '',
    department VARCHAR(3000) NOT NULL,
    is_stopped BOOLEAN NOT NULL DEFAULT FALSE
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

DROP TABLE IF EXISTS tbl_merchant_expense_rules;
CREATE TABLE tbl_merchant_expense_rules (
  merchant_id INTEGER AUTO_INCREMENT PRIMARY KEY NOT NULL,
  shop_name VARCHAR(255) NOT NULL UNIQUE,
  tax_rate ENUM('8%', '10%', '0%') DEFAULT NULL,
  account_name VARCHAR(255) DEFAULT NULL,
  credit_sub_account_name VARCHAR(255) DEFAULT NULL,
  cash_sub_account_name VARCHAR(255) DEFAULT NULL,
  is_deleted BOOLEAN NOT NULL DEFAULT FALSE,
  created_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
  updated_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP ON UPDATE CURRENT_TIMESTAMP,
  INDEX idx_account_name (account_name)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

DROP TABLE IF EXISTS tbl_accounts;
CREATE TABLE tbl_accounts (
  account_id  BIGINT UNSIGNED NOT NULL AUTO_INCREMENT PRIMARY KEY,
  code        VARCHAR(16)     NOT NULL UNIQUE,
  name        VARCHAR(128)    NOT NULL,
  cost_bucket ENUM('COGS', 'SGA', '') NULL DEFAULT NULL,
  description TEXT            NOT NULL,
  priority    INT             NOT NULL DEFAULT 50,
  is_deleted  BOOLEAN DEFAULT FALSE,
  created_at  TIMESTAMP       NOT NULL DEFAULT CURRENT_TIMESTAMP,
  updated_at  TIMESTAMP       NOT NULL DEFAULT CURRENT_TIMESTAMP ON UPDATE CURRENT_TIMESTAMP,
  KEY idx_cost_bucket (cost_bucket),
  KEY idx_name (name)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci;

DROP TABLE IF EXISTS tbl_sub_accounts;
CREATE TABLE tbl_sub_accounts (
  sub_account_id BIGINT UNSIGNED     NOT NULL AUTO_INCREMENT PRIMARY KEY,
  account_id     BIGINT UNSIGNED     NOT NULL,
  side           ENUM('CASH', 'CREDIT') NOT NULL,
  code           VARCHAR(16)         NOT NULL,
  name           VARCHAR(128)        NOT NULL,
  description    TEXT                NOT NULL,
  priority       INT                 NOT NULL DEFAULT 50,
  is_deleted  BOOLEAN DEFAULT FALSE,
  -- NULL for deleted rows so the unique key only applies to active sub-accounts.
  active_key     TINYINT AS (IF(is_deleted = FALSE, 1, NULL)) VIRTUAL,
  created_at     TIMESTAMP           NOT NULL DEFAULT CURRENT_TIMESTAMP,
  updated_at     TIMESTAMP           NOT NULL DEFAULT CURRENT_TIMESTAMP ON UPDATE CURRENT_TIMESTAMP,
  UNIQUE KEY uq_account_side_subcode (account_id, side, code, active_key),
  CONSTRAINT fk_sub_accounts_account
    FOREIGN KEY (account_id) REFERENCES tbl_accounts (account_id)
    ON DELETE CASCADE
    ON UPDATE CASCADE
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci;

DROP TABLE IF EXISTS tbl_cash_file;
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

DROP TABLE IF EXISTS tbl_cash;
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
