-- Apply once to an existing database. For a new database, ds.sql already includes this column.
ALTER TABLE tbl_nakusu
    ADD COLUMN project_id INT NOT NULL DEFAULT 0 AFTER nakusu_id,
    ADD KEY ix_nakusu_project_settlement (project_id, settlement_id);

-- Backfill from tbl_upsider where the settlement ID belongs to exactly one project.
UPDATE tbl_nakusu n
JOIN (
    SELECT settlement_id, MIN(project_id) AS project_id
    FROM tbl_upsider
    WHERE settlement_id <> ''
    GROUP BY settlement_id
    HAVING COUNT(DISTINCT project_id) = 1
) u ON u.settlement_id = n.settlement_id
SET n.project_id = u.project_id
WHERE n.project_id = 0;

-- Rows left at 0 had no unambiguous match; review them with:
-- SELECT * FROM tbl_nakusu WHERE project_id = 0;
ALTER TABLE tbl_nakusu ALTER COLUMN project_id DROP DEFAULT;
