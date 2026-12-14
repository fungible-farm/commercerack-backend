-- Product images (commercerack-media). Bytes live in object storage; rows hold keys + public URLs.
CREATE TABLE product_media (
    id           uuid PRIMARY KEY,
    shop_id      uuid NOT NULL REFERENCES shops(id) ON DELETE CASCADE,
    product_id   uuid NOT NULL,
    position     integer NOT NULL CHECK (position >= 0),
    alt          text NOT NULL DEFAULT '' CHECK (length(alt) <= 512),
    content_type text NOT NULL CHECK (content_type IN ('image/jpeg', 'image/png', 'image/gif', 'image/webp')),
    byte_size    integer NOT NULL CHECK (byte_size > 0),
    width        integer NOT NULL CHECK (width > 0),
    height       integer NOT NULL CHECK (height > 0),
    key          text NOT NULL,
    url          text NOT NULL,
    thumb_key    text NOT NULL,
    thumb_url    text NOT NULL,
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    UNIQUE (shop_id, id),
    UNIQUE (product_id, position),
    FOREIGN KEY (shop_id, product_id) REFERENCES products (shop_id, id) ON DELETE CASCADE
);
SELECT crk_enable_tenant_rls('product_media');
