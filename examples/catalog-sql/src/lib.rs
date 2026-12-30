//! Random `SELECT` statements that are valid in one PostgreSQL catalog.
//!
//! ```
//! use catalog_sql::{Index, Query, SqlCx};
//! use plausible::{Unstructured, UnstructuredExt};
//!
//! let catalog = pgtk_catalog::fixture::pg17();
//! let index = Index::new(&catalog, &["information_schema"]);
//! let query: Query =
//!     Unstructured::new(&[9, 8, 7, 6, 5]).arbitrary_in(&mut SqlCx::new(&index, 4)).unwrap();
//! println!("{query}");
//! ```
//!
//! A [`Query`] is a small typed model, not the AST of pgtk-sql. The AST follows the grammar, so
//! its nodes do not know their types. Here, the context says "an expression of type T goes
//! here", and the catalog answers with the columns, operators, functions and casts that give a T.
//!
//! Each operand has exactly the type that the catalog declares, and each name is qualified. So the
//! statements do not test implicit coercion or the choice between overloads. There are no
//! polymorphic, variadic or set-returning functions, and only `SELECT`.
use pgtk_catalog::*;
use plausible::{ArbitraryIn, Result, Unstructured, UnstructuredExt};
use std::collections::BTreeMap;
use std::fmt::{self, Display, Formatter};

/// A type of the catalog.
pub type Ty = Handle<Type>;

/// What the catalog offers, indexed by the type that each thing produces. Build it once.
pub struct Index<'cat> {
    cat: &'cat Catalog,
    tables: Vec<Handle<Relation>>,
    ops: BTreeMap<Ty, Vec<Handle<Operator>>>,
    funcs: BTreeMap<Ty, Vec<Handle<Function>>>,
    aggs: Vec<Handle<Function>>,
    casts: BTreeMap<Ty, Vec<Ty>>,
    bool_: Ty,
}

impl<'cat> Index<'cat> {
    /// `schemas`: where tables come from. Operators, functions and types come from everywhere.
    pub fn new(cat: &'cat Catalog, schemas: &[&str]) -> Self {
        let real = |t: Ty| !matches!(cat[t].kind, TypeKind::Pseudo(_));
        let mut ops = BTreeMap::<_, Vec<_>>::new();
        for (h, o) in cat.operators() {
            if real(o.result) && real(o.right) && o.left.is_none_or(real) {
                ops.entry(o.result).or_default().push(h);
            }
        }
        let (mut funcs, mut aggs) = (BTreeMap::<_, Vec<_>>::new(), vec![]);
        for (h, f) in cat.functions() {
            let simple = real(f.returns)
                && !f.returns_set
                && f.variadic.is_none()
                && f.arguments.iter().all(|a| a.mode == ArgMode::In && real(a.ty));
            match f.kind {
                FunctionKind::Function if simple => funcs.entry(f.returns).or_default().push(h),
                FunctionKind::Aggregate
                    if simple
                        && !f.arguments.is_empty()
                        && f.aggregate
                            .as_ref()
                            .is_some_and(|a| a.kind == AggregateKind::Normal) =>
                {
                    aggs.push(h)
                }
                _ => {}
            }
        }
        let mut casts = BTreeMap::<_, Vec<_>>::new();
        for (_, c) in cat.casts() {
            if real(c.source) && real(c.target) && c.source != c.target {
                casts.entry(c.target).or_default().push(c.source);
            }
        }
        let tables = cat
            .relations()
            .filter(|(_, r)| {
                schemas.contains(&cat[r.schema].name.as_str())
                    && r.columns.iter().any(|c| real(c.ty))
            })
            .map(|(h, _)| h)
            .collect();
        Index { cat, tables, ops, funcs, aggs, casts, bool_: cat.builtin(Builtin::Bool) }
    }
    fn real(&self, t: Ty) -> bool {
        !matches!(self.cat[t].kind, TypeKind::Pseudo(_))
    }
}

/// A table that expressions can refer to, by its alias.
#[derive(Clone, Debug)]
struct Visible {
    alias: String,
    columns: Vec<(String, Ty)>,
}

/// The context: where in which query are we, and what is wanted here.
pub struct SqlCx<'i, 'cat> {
    ix: &'i Index<'cat>,
    /// One entry for each query level, outermost first.
    levels: Vec<Vec<Visible>>,
    /// Levels below this are out of bounds (inside an aggregate's argument).
    floor: usize,
    want: Ty,
    /// The single column that a scalar subquery must return.
    want_row: Option<Ty>,
    depth: u32,
    aliases: u32,
}
impl<'i, 'cat> SqlCx<'i, 'cat> {
    /// A context for a whole statement. `depth` limits the nesting; 5 gives varied statements.
    pub fn new(ix: &'i Index<'cat>, depth: u32) -> Self {
        SqlCx { ix, levels: vec![], floor: 0, want: ix.bool_, want_row: None, depth, aliases: 0 }
    }
    fn alias(&mut self, p: &str) -> String {
        self.aliases += 1;
        format!("{p}{}", self.aliases)
    }
    fn columns(&self) -> impl Iterator<Item = (&str, &str, Ty)> {
        self.levels[self.floor..]
            .iter()
            .flatten()
            .flat_map(|t| t.columns.iter().map(move |(c, ty)| (t.alias.as_str(), c.as_str(), *ty)))
    }
    fn deeper<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        self.depth -= 1;
        let r = f(self);
        self.depth += 1;
        r
    }
    fn expr<'a>(&mut self, u: &mut Unstructured<'a>, ty: Ty) -> Result<Expr> {
        let old = std::mem::replace(&mut self.want, ty);
        let r = self.deeper(|cx| u.arbitrary_in::<ExprKind, _>(cx));
        self.want = old;
        Ok(Expr { ty, kind: Box::new(r?) })
    }
    // `when` guards for the derive.
    fn has_column(&self) -> bool {
        self.columns().any(|c| c.2 == self.want)
    }
    fn can_nest(&self) -> bool {
        self.depth > 0
    }
    fn has_op(&self) -> bool {
        self.can_nest() && self.ix.ops.contains_key(&self.want)
    }
    fn has_func(&self) -> bool {
        self.can_nest() && self.ix.funcs.contains_key(&self.want)
    }
    fn has_cast(&self) -> bool {
        self.can_nest() && self.ix.casts.contains_key(&self.want)
    }
    fn nest_bool(&self) -> bool {
        self.can_nest() && self.want == self.ix.bool_
    }
    fn can_subquery(&self) -> bool {
        self.depth > 1
    }
}

/// An expression, with its type.
#[derive(Debug, Clone)]
struct Expr {
    ty: Ty,
    kind: Box<ExprKind>,
}

/// The literal comes first: it is the choice when the bytes run out.
#[derive(Debug, Clone, ArbitraryIn)]
#[arbitrary_in(context = SqlCx<'_, '_>)]
enum ExprKind {
    Lit(Literal),
    #[arbitrary_in(when = SqlCx::has_column)]
    Col(ColumnRef),
    #[arbitrary_in(when = SqlCx::has_op)]
    Op(OpCall),
    #[arbitrary_in(when = SqlCx::has_func)]
    Func(FuncCall),
    #[arbitrary_in(when = SqlCx::has_cast)]
    Cast(CastExpr),
    #[arbitrary_in(when = SqlCx::nest_bool)]
    And(#[arbitrary_in(with = same)] Expr, #[arbitrary_in(with = same)] Expr),
    #[arbitrary_in(when = SqlCx::nest_bool)]
    IsNull(#[arbitrary_in(with = any_expr)] Expr),
    #[arbitrary_in(when = SqlCx::can_nest)]
    Case {
        #[arbitrary_in(with = boolean)]
        when: Expr,
        #[arbitrary_in(with = same)]
        then: Expr,
        #[arbitrary_in(with = same)]
        or: Expr,
    },
    #[arbitrary_in(when = SqlCx::can_subquery)]
    Scalar(#[arbitrary_in(with = scalar)] Query),
}

fn same<'a>(u: &mut Unstructured<'a>, cx: &mut SqlCx) -> Result<Expr> {
    let t = cx.want;
    cx.expr(u, t)
}
fn boolean<'a>(u: &mut Unstructured<'a>, cx: &mut SqlCx) -> Result<Expr> {
    let t = cx.ix.bool_;
    cx.expr(u, t)
}
/// An expression of a type that some visible column has.
fn any_expr<'a>(u: &mut Unstructured<'a>, cx: &mut SqlCx) -> Result<Expr> {
    let tys: Vec<Ty> = cx.columns().map(|c| c.2).collect();
    let t = if tys.is_empty() { cx.ix.bool_ } else { *u.choose(&tys)? };
    cx.expr(u, t)
}
fn scalar<'a>(u: &mut Unstructured<'a>, cx: &mut SqlCx) -> Result<Query> {
    cx.want_row = Some(cx.want);
    u.arbitrary_in(cx)
}

#[derive(Debug, Clone)]
struct Literal(String);
impl<'a, 'i, 'cat> ArbitraryIn<'a, SqlCx<'i, 'cat>> for Literal {
    fn arbitrary_in(u: &mut Unstructured<'a>, cx: &mut SqlCx<'i, 'cat>) -> Result<Self> {
        let cat = cx.ix.cat;
        let text = match (&cat[cx.want].kind, cat.as_builtin(cx.want)) {
            (TypeKind::Enum { labels }, _) if !labels.is_empty() => {
                Some(u.choose(labels)?.to_string())
            }
            (_, Some(Builtin::Bool)) => Some(u.arbitrary::<bool>()?.to_string()),
            (
                _,
                Some(
                    Builtin::Int2
                    | Builtin::Int4
                    | Builtin::Int8
                    | Builtin::Numeric
                    | Builtin::Float8
                    | Builtin::Text,
                ),
            ) => Some(u.arbitrary::<i16>()?.to_string()),
            (_, Some(Builtin::Date | Builtin::Timestamptz)) => {
                Some(format!("20{:02}-01-{:02}", u.int_in_range(0..=30)?, u.int_in_range(1..=31)?))
            }
            _ => None,
        };
        let ty = TypeName(cat, cx.want);
        Ok(Literal(match text {
            Some(t) => format!("'{}'::{ty}", t.replace('\'', "''")),
            None => format!("NULL::{ty}"),
        }))
    }
}

#[derive(Debug, Clone)]
struct ColumnRef(String, String);
impl<'a, 'i, 'cat> ArbitraryIn<'a, SqlCx<'i, 'cat>> for ColumnRef {
    fn arbitrary_in(u: &mut Unstructured<'a>, cx: &mut SqlCx<'i, 'cat>) -> Result<Self> {
        let c: Vec<_> = cx.columns().filter(|c| c.2 == cx.want).collect();
        let (t, c, _) = *u.choose(&c)?;
        Ok(ColumnRef(t.into(), c.into()))
    }
}

#[derive(Debug, Clone)]
struct OpCall {
    name: String,
    left: Option<Expr>,
    right: Expr,
}
impl<'a, 'i, 'cat> ArbitraryIn<'a, SqlCx<'i, 'cat>> for OpCall {
    fn arbitrary_in(u: &mut Unstructured<'a>, cx: &mut SqlCx<'i, 'cat>) -> Result<Self> {
        let o = &cx.ix.cat[*u.choose(&cx.ix.ops[&cx.want])?];
        Ok(OpCall {
            name: format!("OPERATOR({}.{})", q(&cx.ix.cat[o.schema].name), o.name),
            left: o.left.map(|t| cx.expr(u, t)).transpose()?,
            right: cx.expr(u, o.right)?,
        })
    }
}

#[derive(Debug, Clone)]
struct FuncCall {
    name: String,
    args: Vec<Expr>,
}
impl FuncCall {
    fn of<'a>(u: &mut Unstructured<'a>, cx: &mut SqlCx, h: Handle<Function>) -> Result<Self> {
        let f = &cx.ix.cat[h];
        let args = f.arguments.iter().map(|a| cx.expr(u, a.ty)).collect::<Result<_>>()?;
        Ok(FuncCall { name: format!("{}.{}", q(&cx.ix.cat[f.schema].name), q(&f.name)), args })
    }
}
impl<'a, 'i, 'cat> ArbitraryIn<'a, SqlCx<'i, 'cat>> for FuncCall {
    fn arbitrary_in(u: &mut Unstructured<'a>, cx: &mut SqlCx<'i, 'cat>) -> Result<Self> {
        let h = *u.choose(&cx.ix.funcs[&cx.want])?;
        Self::of(u, cx, h)
    }
}

#[derive(Debug, Clone)]
struct CastExpr(Expr, String);
impl<'a, 'i, 'cat> ArbitraryIn<'a, SqlCx<'i, 'cat>> for CastExpr {
    fn arbitrary_in(u: &mut Unstructured<'a>, cx: &mut SqlCx<'i, 'cat>) -> Result<Self> {
        let (to, from) = (cx.want, *u.choose(&cx.ix.casts[&cx.want])?);
        Ok(CastExpr(cx.expr(u, from)?, TypeName(cx.ix.cat, to).to_string()))
    }
}

#[derive(Debug, Clone)]
enum Source {
    Table(String),
    Derived(Query),
}
#[derive(Debug, Clone)]
struct FromItem {
    source: Source,
    alias: String,
    on: Option<Expr>,
}

/// A `SELECT` statement. `Display` gives the SQL.
#[derive(Debug, Clone)]
pub struct Query {
    from: Vec<FromItem>,
    items: Vec<(Item, Ty)>,
    filter: Option<Expr>,
    group: Vec<ColumnRef>,
    limit: bool,
}
#[derive(Debug, Clone)]
enum Item {
    Expr(Expr),
    Group(ColumnRef),
    Agg(FuncCall),
}

impl Query {
    /// The type of each result column.
    pub fn types(&self) -> Vec<Ty> {
        self.items.iter().map(|i| i.1).collect()
    }
}

impl<'a, 'i, 'cat> ArbitraryIn<'a, SqlCx<'i, 'cat>> for Query {
    /// FROM first, although SQL writes it second: it decides what everything else can say.
    fn arbitrary_in(u: &mut Unstructured<'a>, cx: &mut SqlCx<'i, 'cat>) -> Result<Self> {
        let row = cx.want_row.take();
        cx.levels.push(vec![]);
        let r = Self::body(u, cx, row);
        cx.levels.pop();
        r
    }
}
impl Query {
    fn aggregates(u: &mut Unstructured, cx: &mut SqlCx) -> Result<Vec<(Item, Ty)>> {
        (0..u.int_in_range(1..=3)?)
            .map(|_| {
                let h = *u.choose(&cx.ix.aggs)?;
                Ok((Item::Agg(FuncCall::of(u, cx, h)?), cx.ix.cat[h].returns))
            })
            .collect()
    }

    fn body<'a>(u: &mut Unstructured<'a>, cx: &mut SqlCx, row: Option<Ty>) -> Result<Self> {
        let me = cx.levels.len() - 1;
        let mut from = vec![];
        loop {
            let alias = cx.alias("t");
            let (source, columns) = if cx.depth > 1 && u.ratio(1, 4)? {
                // A derived table sees the outer queries, but not its siblings.
                let siblings = std::mem::take(&mut cx.levels[me]);
                let sub = cx.deeper(|cx| u.arbitrary_in::<Query, _>(cx));
                cx.levels[me] = siblings;
                let sub = sub?;
                let cols = sub
                    .types()
                    .into_iter()
                    .enumerate()
                    .map(|(n, t)| (format!("c{n}"), t))
                    .collect();
                (Source::Derived(sub), cols)
            } else {
                let r = &cx.ix.cat[*u.choose(&cx.ix.tables)?];
                let cols = r
                    .columns
                    .iter()
                    .filter(|c| cx.ix.real(c.ty))
                    .map(|c| (c.name.to_string(), c.ty))
                    .collect();
                (Source::Table(format!("{}.{}", q(&cx.ix.cat[r.schema].name), q(&r.name))), cols)
            };
            cx.levels[me].push(Visible { alias: alias.clone(), columns });
            let on = if from.is_empty() { None } else { Some(cx.expr(u, cx.ix.bool_)?) };
            from.push(FromItem { source, alias, on });
            if from.len() >= 3 || !u.ratio(1, 3)? {
                break;
            }
        }
        let filter = if u.arbitrary()? { Some(cx.expr(u, cx.ix.bool_)?) } else { None };
        let (mut items, mut group) = (vec![], vec![]);
        if let Some(t) = row {
            items.push((Item::Expr(cx.expr(u, t)?), t));
        } else if u.ratio(1, 3)? {
            // Grouped: an item is a grouping column or an aggregate.
            for v in &cx.levels[me] {
                for (c, t) in &v.columns {
                    if group.len() < 3 && cx.ix.cat.btree_ordering(*t).is_some() && u.ratio(1, 4)? {
                        let c = ColumnRef(v.alias.clone(), c.clone());
                        group.push(c.clone());
                        items.push((Item::Group(c), *t));
                    }
                }
            }
            // An aggregate over only outer columns would belong to the outer query.
            let floor = std::mem::replace(&mut cx.floor, me);
            let aggregates = Self::aggregates(u, cx);
            cx.floor = floor;
            items.extend(aggregates?);
        } else {
            for _ in 0..u.int_in_range(1..=4)? {
                let e = any_expr(u, cx)?;
                let t = e.ty;
                items.push((Item::Expr(e), t));
            }
        }
        Ok(Query { from, items, filter, group, limit: row.is_some() })
    }
}

// ---- rendering ----
fn q(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}
struct TypeName<'c>(&'c Catalog, Ty);
impl Display for TypeName<'_> {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        let t = &self.0[self.1];
        write!(f, "{}.{}", q(&self.0[t.schema].name), q(&t.name))
    }
}
struct List<'x, T>(&'x [T]);
impl<T: Display> Display for List<'_, T> {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        for (n, x) in self.0.iter().enumerate() {
            if n > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{x}")?;
        }
        Ok(())
    }
}
impl Display for ColumnRef {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        write!(f, "{}.{}", q(&self.0), q(&self.1))
    }
}
impl Display for FuncCall {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        write!(f, "{}({})", self.name, List(&self.args))
    }
}
impl Display for Expr {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        match &*self.kind {
            ExprKind::Lit(l) => write!(f, "{}", l.0),
            ExprKind::Col(c) => write!(f, "{c}"),
            ExprKind::Op(OpCall { name, left: Some(l), right }) => {
                write!(f, "({l} {name} {right})")
            }
            ExprKind::Op(OpCall { name, right, .. }) => write!(f, "({name} {right})"),
            ExprKind::Func(c) => write!(f, "{c}"),
            ExprKind::Cast(CastExpr(e, t)) => write!(f, "({e})::{t}"),
            ExprKind::And(a, b) => write!(f, "({a} AND {b})"),
            ExprKind::IsNull(e) => write!(f, "({e} IS NULL)"),
            ExprKind::Case { when, then, or } => {
                write!(f, "CASE WHEN {when} THEN {then} ELSE {or} END")
            }
            ExprKind::Scalar(s) => write!(f, "({s})"),
        }
    }
}
impl Display for Query {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        f.write_str("SELECT ")?;
        for (n, (i, _)) in self.items.iter().enumerate() {
            if n > 0 {
                f.write_str(", ")?;
            }
            match i {
                Item::Expr(e) => write!(f, "{e}")?,
                Item::Group(c) => write!(f, "{c}")?,
                Item::Agg(a) => write!(f, "{a}")?,
            }
            write!(f, " AS c{n}")?;
        }
        for (n, i) in self.from.iter().enumerate() {
            f.write_str(if n == 0 { " FROM " } else { " JOIN " })?;
            match &i.source {
                Source::Table(t) => f.write_str(t)?,
                Source::Derived(s) => write!(f, "({s})")?,
            }
            write!(f, " AS {}", i.alias)?;
            if let Some(on) = &i.on {
                write!(f, " ON {on}")?;
            }
        }
        if let Some(w) = &self.filter {
            write!(f, " WHERE {w}")?;
        }
        if !self.group.is_empty() {
            write!(f, " GROUP BY {}", List(&self.group))?;
        }
        if self.limit {
            f.write_str(" LIMIT 1")?;
        }
        Ok(())
    }
}
