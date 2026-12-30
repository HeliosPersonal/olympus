ALTER TABLE olympus.task ADD COLUMN budget_usd_micros bigint NULL CHECK (budget_usd_micros > 0);
