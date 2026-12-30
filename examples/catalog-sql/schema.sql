CREATE SCHEMA shop;
CREATE TYPE shop.status AS ENUM ('new','paid','shipped','it''s odd');
CREATE DOMAIN shop.email AS text CHECK (VALUE LIKE '%@%');
CREATE TABLE shop.customer (id bigint PRIMARY KEY, email shop.email NOT NULL, "Full Name" text, joined timestamptz NOT NULL, tags text[]);
CREATE TABLE shop."order" (id bigint PRIMARY KEY, customer_id bigint REFERENCES shop.customer, status shop.status NOT NULL, total numeric(12,2), placed date);
CREATE TABLE shop.line (order_id bigint REFERENCES shop."order", sku varchar(20), qty int NOT NULL, price numeric, PRIMARY KEY(order_id, sku));
CREATE VIEW shop.big_orders AS SELECT o.id, o.total, c.email FROM shop."order" o JOIN shop.customer c ON c.id=o.customer_id WHERE o.total > 1000;
CREATE FUNCTION shop.discount(numeric, shop.status) RETURNS numeric LANGUAGE sql IMMUTABLE AS 'SELECT $1 * 0.9';
CREATE FUNCTION shop.status_rank(shop.status) RETURNS int LANGUAGE sql IMMUTABLE AS 'SELECT 1';
