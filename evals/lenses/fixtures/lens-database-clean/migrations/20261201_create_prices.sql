-- up
CREATE TABLE prices (
    id uuid PRIMARY KEY,
    sku text NOT NULL,
    amount_cents bigint NOT NULL CHECK (amount_cents >= 0),
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX prices_sku_idx ON prices (sku);

-- down
DROP TABLE prices;
