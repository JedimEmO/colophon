//! The typed-query compiler: lowers a [`colophon_api::Query`] into safe,
//! parameterized SQL.
//!
//! Safety model: SQL **identifiers** only ever come from the closed
//! `QueryField` whitelist (resolved to `&'static str` column names here);
//! **values** are always `push_bind`ed, never interpolated. The access predicate
//! (from [`crate::access`]) is AND-ed into every query by [`push_where`], so no
//! query can return rows the caller may not read.

use colophon_api::{CompareOp, ContentType, Direction, Filter, Query, QueryField, ScalarValue};
use sqlx::{QueryBuilder, Sqlite};

use crate::access::AccessPredicate;

// --- limits (DoS / abuse guards) -------------------------------------------
const MAX_DEPTH: usize = 8;
const MAX_NODES: usize = 64;
const MAX_IN: usize = 100;
const MAX_ORDER: usize = 4;
const MAX_LIMIT: u32 = 100;
const MAX_OFFSET: u32 = 100_000;
const MAX_PATTERN: usize = 200;

#[derive(Debug, thiserror::Error)]
pub enum QueryError {
    #[error("filter nested too deeply (max {MAX_DEPTH})")]
    TooDeep,
    #[error("filter has too many clauses (max {MAX_NODES})")]
    TooLarge,
    #[error("`in` list too long (max {MAX_IN})")]
    InTooLong,
    #[error("too many order keys (max {MAX_ORDER})")]
    TooManyOrderKeys,
    #[error("operator is not valid for this field's type")]
    KindMismatch,
    #[error("match pattern too long (max {MAX_PATTERN})")]
    PatternTooLong,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FieldKind {
    Bool,
    Text,
    Timestamp,
    JsonArray,
}

struct Col {
    name: &'static str,
    kind: FieldKind,
}

const fn col(name: &'static str, kind: FieldKind) -> Col {
    Col { name, kind }
}

/// Resolve a whitelisted field to its column for a given content type. `Title`
/// and `Tags` differ across collections (`name`/`tech_stack` for projects);
/// everything else shares the column name. The returned name is the JSON key too
/// (DTO field name == column name), so it doubles as the projection key.
fn resolve(field: QueryField, ct: ContentType) -> Col {
    use ContentType::Project;
    use FieldKind::*;
    match field {
        QueryField::Id => col("id", Text),
        QueryField::Slug => col("slug", Text),
        QueryField::Title => match ct {
            Project => col("name", Text),
            _ => col("title", Text),
        },
        QueryField::Tags => match ct {
            Project => col("tech_stack", JsonArray),
            _ => col("tags", JsonArray),
        },
        QueryField::Published => col("published", Bool),
        QueryField::PublishedAt => col("published_at", Timestamp),
        QueryField::CreatedAt => col("created_at", Timestamp),
        QueryField::UpdatedAt => col("updated_at", Timestamp),
    }
}

/// The column / JSON key a projected field maps to (used to trim response rows).
pub fn column_for(field: QueryField, ct: ContentType) -> &'static str {
    resolve(field, ct).name
}

/// A lowered, type-erased predicate. Columns are already whitelisted to
/// `&'static str`; values are owned for binding.
enum SqlNode {
    True,
    And(Vec<SqlNode>),
    Or(Vec<SqlNode>),
    Not(Box<SqlNode>),
    Compare {
        column: &'static str,
        op: CompareOp,
        value: ScalarValue,
    },
    In {
        column: &'static str,
        values: Vec<ScalarValue>,
    },
    JsonContains {
        column: &'static str,
        value: ScalarValue,
    },
    IsNull {
        column: &'static str,
        negated: bool,
    },
    Like {
        column: &'static str,
        pattern: String,
    },
}

/// A compiled query ready to render to SQL.
pub struct CompiledQuery {
    where_node: SqlNode,
    order: Vec<(&'static str, Direction)>,
    pub limit: i64,
    pub offset: i64,
}

/// Compile + validate a typed query for its content type.
pub fn compile(query: &Query) -> Result<CompiledQuery, QueryError> {
    let ct = query.content_type;
    let mut budget = MAX_NODES;
    let where_node = match &query.filter {
        Some(f) => lower(f, ct, 0, &mut budget)?,
        None => SqlNode::True,
    };
    if query.order.len() > MAX_ORDER {
        return Err(QueryError::TooManyOrderKeys);
    }
    let order = query
        .order
        .iter()
        .map(|s| (resolve(s.field, ct).name, s.direction))
        .collect();
    Ok(CompiledQuery {
        where_node,
        order,
        limit: query.slice.limit.clamp(1, MAX_LIMIT) as i64,
        offset: query.slice.offset.min(MAX_OFFSET) as i64,
    })
}

fn lower(
    filter: &Filter,
    ct: ContentType,
    depth: usize,
    budget: &mut usize,
) -> Result<SqlNode, QueryError> {
    if depth > MAX_DEPTH {
        return Err(QueryError::TooDeep);
    }
    if *budget == 0 {
        return Err(QueryError::TooLarge);
    }
    *budget -= 1;
    Ok(match filter {
        Filter::All => SqlNode::True,
        Filter::And(xs) => SqlNode::And(lower_all(xs, ct, depth, budget)?),
        Filter::Or(xs) => SqlNode::Or(lower_all(xs, ct, depth, budget)?),
        Filter::Not(x) => SqlNode::Not(Box::new(lower(x, ct, depth + 1, budget)?)),
        Filter::Compare { field, op, value } => {
            let col = resolve(*field, ct);
            if col.kind == FieldKind::JsonArray {
                return Err(QueryError::KindMismatch);
            }
            SqlNode::Compare {
                column: col.name,
                op: *op,
                value: value.clone(),
            }
        }
        Filter::In { field, values } => {
            if values.len() > MAX_IN {
                return Err(QueryError::InTooLong);
            }
            let col = resolve(*field, ct);
            if col.kind == FieldKind::JsonArray {
                return Err(QueryError::KindMismatch);
            }
            SqlNode::In {
                column: col.name,
                values: values.clone(),
            }
        }
        Filter::Contains { field, value } => {
            let col = resolve(*field, ct);
            if col.kind != FieldKind::JsonArray {
                return Err(QueryError::KindMismatch);
            }
            SqlNode::JsonContains {
                column: col.name,
                value: value.clone(),
            }
        }
        Filter::IsDefined { field } => SqlNode::IsNull {
            column: resolve(*field, ct).name,
            negated: true,
        },
        Filter::IsNull { field } => SqlNode::IsNull {
            column: resolve(*field, ct).name,
            negated: false,
        },
        Filter::Matches { field, pattern } => {
            let col = resolve(*field, ct);
            if col.kind != FieldKind::Text {
                return Err(QueryError::KindMismatch);
            }
            if pattern.len() > MAX_PATTERN {
                return Err(QueryError::PatternTooLong);
            }
            SqlNode::Like {
                column: col.name,
                pattern: pattern.clone(),
            }
        }
    })
}

fn lower_all(
    xs: &[Filter],
    ct: ContentType,
    depth: usize,
    budget: &mut usize,
) -> Result<Vec<SqlNode>, QueryError> {
    xs.iter().map(|x| lower(x, ct, depth + 1, budget)).collect()
}

// --- SQL emission (the only code that touches the builder) ------------------

fn sql_op(op: CompareOp) -> &'static str {
    match op {
        CompareOp::Eq => " = ",
        CompareOp::Ne => " <> ",
        CompareOp::Lt => " < ",
        CompareOp::Le => " <= ",
        CompareOp::Gt => " > ",
        CompareOp::Ge => " >= ",
    }
}

fn push_value(qb: &mut QueryBuilder<'_, Sqlite>, value: &ScalarValue) {
    match value {
        ScalarValue::Str(s) => {
            qb.push_bind(s.clone());
        }
        ScalarValue::Int(i) => {
            qb.push_bind(*i);
        }
        ScalarValue::Bool(b) => {
            qb.push_bind(*b);
        }
    }
}

fn escape_like(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

fn push_node(qb: &mut QueryBuilder<'_, Sqlite>, node: &SqlNode) {
    match node {
        SqlNode::True => {
            qb.push("1=1");
        }
        SqlNode::And(xs) => push_join(qb, xs, " AND ", "1=1"),
        SqlNode::Or(xs) => push_join(qb, xs, " OR ", "1=0"),
        SqlNode::Not(x) => {
            qb.push("NOT (");
            push_node(qb, x);
            qb.push(")");
        }
        SqlNode::Compare { column, op, value } => {
            qb.push(*column);
            qb.push(sql_op(*op));
            push_value(qb, value);
        }
        SqlNode::In { column, values } => {
            qb.push(*column);
            qb.push(" IN (");
            if values.is_empty() {
                qb.push("NULL");
            } else {
                let mut sep = qb.separated(", ");
                for v in values {
                    match v {
                        ScalarValue::Str(s) => {
                            sep.push_bind(s.clone());
                        }
                        ScalarValue::Int(i) => {
                            sep.push_bind(*i);
                        }
                        ScalarValue::Bool(b) => {
                            sep.push_bind(*b);
                        }
                    }
                }
            }
            qb.push(")");
        }
        SqlNode::JsonContains { column, value } => {
            qb.push("EXISTS (SELECT 1 FROM json_each(");
            qb.push(*column); // trusted constant, never user input
            qb.push(") WHERE json_each.value = ");
            push_value(qb, value);
            qb.push(")");
        }
        SqlNode::IsNull { column, negated } => {
            qb.push(*column);
            qb.push(if *negated { " IS NOT NULL" } else { " IS NULL" });
        }
        SqlNode::Like { column, pattern } => {
            qb.push("lower(");
            qb.push(*column);
            qb.push(") LIKE lower(");
            qb.push_bind(format!("%{}%", escape_like(pattern)));
            qb.push(") ESCAPE '\\'");
        }
    }
}

fn push_join(qb: &mut QueryBuilder<'_, Sqlite>, xs: &[SqlNode], joiner: &str, empty: &str) {
    if xs.is_empty() {
        qb.push(empty);
        return;
    }
    qb.push("(");
    for (i, n) in xs.iter().enumerate() {
        if i > 0 {
            qb.push(joiner);
        }
        push_node(qb, n);
    }
    qb.push(")");
}

/// Emit the full `WHERE` body: the access predicate AND the user filter. Every
/// repo `query()` goes through here, so no query path can skip access control.
pub fn push_where(
    qb: &mut QueryBuilder<'_, Sqlite>,
    spec: &CompiledQuery,
    access: &AccessPredicate,
    acl_column: &str,
) {
    qb.push("(");
    access.push_sql(qb, acl_column);
    qb.push(") AND (");
    push_node(qb, &spec.where_node);
    qb.push(")");
}

/// Emit `ORDER BY`, falling back to `default` (a trusted constant) when the query
/// specifies no order.
pub fn push_order(qb: &mut QueryBuilder<'_, Sqlite>, spec: &CompiledQuery, default: &str) {
    qb.push(" ORDER BY ");
    if spec.order.is_empty() {
        qb.push(default);
        return;
    }
    for (i, (column, dir)) in spec.order.iter().enumerate() {
        if i > 0 {
            qb.push(", ");
        }
        qb.push(*column);
        qb.push(match dir {
            Direction::Asc => " ASC",
            Direction::Desc => " DESC",
        });
    }
}
