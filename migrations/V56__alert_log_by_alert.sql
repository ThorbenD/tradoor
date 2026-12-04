-- An alert's log lines, found without reading the whole log: the status page
-- counts each script alert's firings, and deleting an alert clears its lines'
-- link to it (ON DELETE SET NULL), which read the whole log for each one.
CREATE INDEX alert_log_alert_idx ON alert_log (alert_id) WHERE alert_id IS NOT NULL;
