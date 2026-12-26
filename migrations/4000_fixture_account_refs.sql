-- Synthetic account references allow the isolated delivery fixture to use the
-- same registration path without referring to a provider credential.
ALTER TABLE olympus.provider_account
    DROP CONSTRAINT provider_account_secret_ref_check;

ALTER TABLE olympus.provider_account
    ADD CONSTRAINT provider_account_secret_ref_check
    CHECK (secret_ref ~ '^olympus-(provider|fixture)-[a-z0-9]([a-z0-9-]{0,38}[a-z0-9])?$');
