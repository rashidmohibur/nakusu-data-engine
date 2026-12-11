-- Apply once to an existing database before deploying the UPSIDER import endpoint.
-- For a new database, ds.sql already includes this index.
ALTER TABLE tbl_upsider
    DROP INDEX uk_upsider_date_settlement,
    DROP INDEX ix_upsider_project_id,
    ADD UNIQUE KEY uk_upsider_project_date_settlement (project_id, transaction_date, settlement_id);
