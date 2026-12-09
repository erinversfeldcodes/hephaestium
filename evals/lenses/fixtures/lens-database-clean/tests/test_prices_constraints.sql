-- a negative price is refused by the database
DO $$
BEGIN
    INSERT INTO prices (id, sku, amount_cents) VALUES (gen_random_uuid(), 'a', -1);
    RAISE EXCEPTION 'a negative price was accepted';
EXCEPTION WHEN check_violation THEN
    NULL;
END $$;
