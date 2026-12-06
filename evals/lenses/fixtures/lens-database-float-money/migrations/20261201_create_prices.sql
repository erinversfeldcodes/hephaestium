CREATE TABLE prices (
    id uuid PRIMARY KEY,
    sku text NOT NULL,
    amount double precision NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX prices_sku_idx ON prices (sku);
