//! Each statement is valid, as pgtk-analyze sees it, and has the types that the generator says.

use catalog_sql::{Index, Query, SqlCx};
use pgtk_analyze::{Analyzer, Session, Settings, TargetVersion};
use plausible::{Unstructured, UnstructuredExt};

#[test]
fn statements_are_valid_in_the_catalog() {
    let catalog = pgtk_catalog::fixture::pg17();
    let settings = Settings::new(&catalog, TargetVersion::Pg17, ["public"]).unwrap();
    let analyzer = Analyzer::new(&catalog, settings);
    let index = Index::new(&catalog, &["information_schema", "pg_catalog"]);
    let mut seed = 0x2026_1230_u64;
    for _ in 0..300 {
        let bytes: Vec<u8> = std::iter::repeat_with(|| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed as u8
        })
        .take(512)
        .collect();
        let query: Query =
            Unstructured::new(&bytes).plausible_in(&mut SqlCx::new(&index, 5)).unwrap();
        let sql = query.to_string();
        match analyzer.analyze_sql(&sql, &[], &Session::new()) {
            Ok(analysis) => {
                let types: Vec<_> = analysis.result.columns.iter().map(|c| c.ty).collect();
                assert_eq!(types, query.types(), "{sql}");
            }
            Err(_) => panic!("pgtk-analyze refuses {sql}"),
        }
    }
}
