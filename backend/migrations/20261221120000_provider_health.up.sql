-- Remember the last Test result per provider, to show a health badge without re-pinging.
ALTER TABLE providers
    ADD COLUMN last_test_ok   BOOLEAN,
    ADD COLUMN last_tested_at TIMESTAMPTZ;
