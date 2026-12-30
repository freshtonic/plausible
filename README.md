# plausible

Random values that make sense in context: [`arbitrary`](https://docs.rs/arbitrary), with a context.

| Crate | What it is |
|---|---|
| [`plausible`](crates/plausible) | The `ArbitraryIn` trait, and its impls for the standard library. Start with its README. |
| [`plausible-derive`](crates/plausible-derive) | `#[derive(ArbitraryIn)]`. `plausible` re-exports it. |
| [`catalog-sql`](examples/catalog-sql) | An example, not published: `SELECT` statements that are valid in a PostgreSQL catalog. |

```sh
cargo test                                # plausible and plausible-derive
cargo run --example scopes
cargo test --workspace                    # catalog-sql too: the first build takes some minutes
```

To check the statements of `catalog-sql` against a server, make a database from
`examples/catalog-sql/schema.sql` and give its URL:

```sh
createdb shop && psql shop < examples/catalog-sql/schema.sql
cargo run --release -p catalog-sql -- 1000 postgres://localhost/shop shop
```
