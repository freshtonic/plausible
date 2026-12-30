//! Prints random `SELECT` statements, and checks each one.
//!
//! ```sh
//! catalog-sql [COUNT]                       # the built-in PostgreSQL 17 catalog
//! catalog-sql [COUNT] DATABASE_URL SCHEMA   # the tables of a schema in your database
//! ```
//!
//! `pgtk-analyze` checks each statement. With a database, the server checks it too: it prepares
//! the statement, but it does not run it.

use catalog_sql::{Index, Query, SqlCx, Ty};
use pgtk_analyze::{AnalyzeError, Analyzer, Session, Settings, TargetVersion};
use pgtk_catalog::{Catalog, Oid, TypeKind};
use plausible::{Unstructured, UnstructuredExt};
use std::error::Error;

/// The statements that the program prints.
const SHOWN: usize = 5;

/// The bytes for one statement: SplitMix64, so that each run gives the same statements.
fn bytes(seed: u64) -> Vec<u8> {
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    std::iter::repeat_with(|| {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)) as u8
    })
    .take(512)
    .collect()
}

/// The result types that pgtk-analyze gives, or its error.
fn analyze(analyzer: &Analyzer, sql: &str) -> Result<Vec<Ty>, String> {
    match analyzer.analyze_sql(sql, &[], &Session::new()) {
        Ok(analysis) => Ok(analysis.result.columns.iter().map(|c| c.ty).collect()),
        Err(AnalyzeError::Rejected(e)) => Err(format!("{} {}", e.sqlstate(), e.message())),
        Err(AnalyzeError::Diagnostic(e)) => Err(format!("{} {}", e.sqlstate, e.message)),
        Err(AnalyzeError::Unsupported(e)) => Err(format!("unsupported: {}", e.what)),
    }
}

/// The type as the server describes it: a domain is described as its base type.
fn described(catalog: &Catalog, mut ty: Ty) -> Ty {
    while let TypeKind::Domain(domain) = &catalog[ty].kind {
        ty = domain.base;
    }
    ty
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let count: u64 = args.next().map_or(Ok(1000), |n| n.parse())?;
    let (catalog, schema, mut server) = match args.next() {
        Some(url) => {
            let schema = args.next().ok_or("give the schema that has the tables")?;
            let mut client = postgres::Client::connect(&url, postgres::NoTls)?;
            (pgtk_catalog::load(&mut client)?.catalog, schema, Some(client))
        }
        None => (pgtk_catalog::fixture::pg17(), "information_schema".to_owned(), None),
    };
    let version = match catalog.metadata().server_version.major {
        14 => TargetVersion::Pg14,
        15 => TargetVersion::Pg15,
        16 => TargetVersion::Pg16,
        17 => TargetVersion::Pg17,
        18 => TargetVersion::Pg18,
        _ => TargetVersion::Pg19,
    };
    let analyzer = Analyzer::new(&catalog, Settings::new(&catalog, version, ["public"])?);
    let index = Index::new(&catalog, &[schema.as_str()]);
    let judges = if server.is_some() { "pgtk-analyze and the server" } else { "pgtk-analyze" };

    let (mut shown, mut refused) = (0, 0);
    for seed in 0..count {
        let bytes = bytes(seed);
        let query: Query = Unstructured::new(&bytes).arbitrary_in(&mut SqlCx::new(&index, 5))?;
        let sql = query.to_string();
        if shown < SHOWN && (100..400).contains(&sql.len()) {
            println!("{sql};\n");
            shown += 1;
        }
        // The types must agree too, so a judge cannot accept a statement by accident.
        if let Err(e) = analyze(&analyzer, &sql).and_then(|types| {
            (types == query.types()).then_some(()).ok_or("other result types".to_owned())
        }) {
            println!("REFUSED by pgtk-analyze: {e}\n{sql};\n");
            refused += 1;
        }
        if let Some(client) = &mut server {
            let expected: Vec<Oid> =
                query.types().iter().map(|t| catalog[described(&catalog, *t)].oid).collect();
            let problem = match client.prepare(&sql) {
                Ok(s) => {
                    let types = s.columns().iter().map(|c| Oid::from(c.type_().oid()));
                    (!types.eq(expected)).then(|| "other result types".to_owned())
                }
                Err(e) => Some(e.to_string()),
            };
            if let Some(e) = problem {
                println!("REFUSED by the server: {e}\n{sql};\n");
                refused += 1;
            }
        }
    }
    println!("{count} statements for the tables of {schema}, {refused} refused by {judges}");
    if refused > 0 { Err("some statements are not valid".into()) } else { Ok(()) }
}
