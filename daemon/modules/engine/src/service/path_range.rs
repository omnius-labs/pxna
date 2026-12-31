use sqlx::{QueryBuilder, Sqlite};

/// A Library-relative path and everything under it, as the conditions on a path column that the repos of the indexes share.
///
/// The conditions compare the column with constants, so an index on the column serves them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PathRange {
    /// The root of a Library, which every path is under.
    Whole,
    Under {
        path: String,
        lower: String,
        upper: String,
    },
}

impl PathRange {
    pub fn of(path: &str) -> Self {
        let path = path.trim_end_matches('/');
        if path.is_empty() {
            return Self::Whole;
        }
        // `/` is followed by `0` in the order of bytes, so the paths under `path` are exactly those from `path/` up to `path0`.
        Self::Under {
            path: path.to_string(),
            lower: format!("{path}/"),
            upper: format!("{path}0"),
        }
    }

    /// The path without a trailing `/`, or none for the root.
    pub fn path(&self) -> Option<&str> {
        match self {
            Self::Whole => None,
            Self::Under { path, .. } => Some(path),
        }
    }

    /// Appends the condition that `column` is the path or is under it, and nothing for the root.
    pub fn push_at_or_under(&self, sql: &mut QueryBuilder<Sqlite>, column: &str) {
        if let Self::Under { path, lower, upper } = self {
            sql.push(format_args!(" AND ({column} = ")).push_bind(path.as_str());
            sql.push(format_args!(" OR ({column} >= ")).push_bind(lower.as_str());
            sql.push(format_args!(" AND {column} < ")).push_bind(upper.as_str());
            sql.push("))");
        }
    }

    /// Appends the condition that `column` is under the path and is not the path itself, and nothing for the root.
    pub fn push_under(&self, sql: &mut QueryBuilder<Sqlite>, column: &str) {
        if let Self::Under { lower, upper, .. } = self {
            sql.push(format_args!(" AND ({column} >= ")).push_bind(lower.as_str());
            sql.push(format_args!(" AND {column} < ")).push_bind(upper.as_str());
            sql.push(")");
        }
    }
}
