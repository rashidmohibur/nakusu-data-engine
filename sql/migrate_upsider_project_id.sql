-- One-time migration for databases whose tbl_upsider still has target_month.
-- Creates one active, non-test project per distinct month and assigns each
-- existing Upsider row to that project before removing target_month.
-- Review before running; the final ALTER fails rather than accepting NULL project IDs.

CREATE TABLE IF NOT EXISTS tbl_project (
    project_id INT NOT NULL AUTO_INCREMENT PRIMARY KEY,
    project_name VARCHAR(200) NOT NULL DEFAULT '',
    target_month VARCHAR(16) NOT NULL DEFAULT '',
    is_test_project BOOLEAN NOT NULL DEFAULT FALSE,
    is_deleted BOOLEAN NOT NULL DEFAULT FALSE
) ENGINE=InnoDB;

INSERT INTO tbl_project (project_name, target_month, is_test_project, is_deleted)
SELECT months.target_month, months.target_month, FALSE, FALSE
FROM (SELECT DISTINCT target_month FROM tbl_upsider) AS months
WHERE NOT EXISTS (
    SELECT 1
    FROM tbl_project AS p
    WHERE p.project_name = months.target_month
      AND p.target_month = months.target_month
      AND p.is_test_project = FALSE
      AND p.is_deleted = FALSE
);

ALTER TABLE tbl_upsider
    ADD COLUMN project_id INT NULL AFTER upsider_id;

UPDATE tbl_upsider AS u
JOIN (
    SELECT target_month, MIN(project_id) AS project_id
    FROM tbl_project
    WHERE project_name = target_month
      AND is_test_project = FALSE
      AND is_deleted = FALSE
    GROUP BY target_month
) AS p ON p.target_month = u.target_month
SET u.project_id = p.project_id;

SELECT COUNT(*) AS upsiders_without_project
FROM tbl_upsider
WHERE project_id IS NULL;

ALTER TABLE tbl_upsider
    MODIFY project_id INT NOT NULL,
    ADD KEY ix_upsider_project_id (project_id),
    DROP COLUMN target_month;
