-- How each radio sends meshctl its log: 'syslog', over its Wi-Fi or
-- Ethernet, its `before` where it sent it then; or 'api', on its link to
-- meshctl with debug logs on, its `before` whether they were ('true' or
-- 'false').
ALTER TABLE radio_log ADD COLUMN way TEXT NOT NULL DEFAULT 'syslog';
