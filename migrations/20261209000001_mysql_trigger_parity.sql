-- Replaces MySQL trigger STORE_OPTIONGROUPS_CREATED_TS (BEFORE INSERT SET NEW.CREATED_TS = CURRENT_TIMESTAMP);
-- pgloader does not migrate MySQL triggers.
-- ⚠️ GUESS: a column default is equivalent for all callers; unlike the MySQL trigger, an explicit CREATED_TS on insert is kept.
ALTER TABLE store_optiongroups ALTER COLUMN created_ts SET DEFAULT now();
