-- By syslog, where meshctl had each radio send its log: '' if not known, or
-- on its link. Should meshctl be reached elsewhere since, as on another
-- port, a radio still sending it there is set anew rather than taken as
-- set otherwise.
ALTER TABLE radio_log ADD COLUMN ours TEXT NOT NULL DEFAULT '';
