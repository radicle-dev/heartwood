use std::ops::Deref;
use std::str::FromStr;

use sqlite as sql;
use sqlite::Value;

use crate::node;
use crate::node::{Address, UserAgent};

/// Read a repository ID, skipping IDs unsupported by this build.
pub fn supported_repo(row: &sql::Row, column: &str) -> sql::Result<Option<crate::prelude::RepoId>> {
    match crate::prelude::RepoId::from_urn(row.try_read(column)?) {
        Ok(id) => Ok(Some(id)),
        #[cfg(not(feature = "unstable-sha256"))]
        Err(crate::identity::IdError::Length { actual: 32 }) => Ok(None),
        Err(err) => Err(sql::Error {
            code: None,
            message: Some(err.to_string()),
        }),
    }
}

pub(crate) fn repo_row(
    row: sql::Result<sql::Row>,
) -> Option<sql::Result<(crate::prelude::RepoId, sql::Row)>> {
    row.and_then(|row| Ok(supported_repo(&row, "repo")?.map(|id| (id, row))))
        .transpose()
}

/// Run an SQL query inside a transaction.
/// Commits the transaction on success, and rolls back on error.
pub fn transaction<T, E: From<sql::Error>>(
    db: &sql::Connection,
    query: impl FnOnce(&sql::Connection) -> Result<T, E>,
) -> Result<T, E> {
    db.execute("BEGIN")?;

    let result = query(db).and_then(|result| {
        db.execute("COMMIT")?;
        Ok(result)
    });
    // SQLite can keep the transaction open if `COMMIT` fails. On some errors,
    // it has already rolled back, and `ROLLBACK` fails.
    if result.is_err()
        && let Err(e) = db.execute("ROLLBACK")
    {
        log::warn!(target: "db", "`ROLLBACK` failed: {e}");
    }
    result
}

impl sql::BindableWithIndex for node::Features {
    fn bind<I: sql::ParameterIndex>(self, stmt: &mut sql::Statement<'_>, i: I) -> sql::Result<()> {
        (*self.deref() as i64).bind(stmt, i)
    }
}

impl TryFrom<&Value> for node::Features {
    type Error = sql::Error;

    fn try_from(value: &Value) -> Result<Self, Self::Error> {
        match value {
            Value::Integer(bits) => Ok(node::Features::from(*bits as u64)),
            Value::Binary(_) | Value::Float(_) | Value::String(_) | Value::Null => {
                Err(sql::Error {
                    code: None,
                    message: Some(format!(
                        "sql: invalid type `{:?}` for node features",
                        value.kind()
                    )),
                })
            }
        }
    }
}

impl TryFrom<&sql::Value> for Address {
    type Error = sql::Error;

    fn try_from(value: &sql::Value) -> Result<Self, Self::Error> {
        match value {
            sql::Value::String(s) => Address::from_str(s.as_str()).map_err(|e| sql::Error {
                code: None,
                message: Some(e.to_string()),
            }),
            sql::Value::Binary(_)
            | sql::Value::Float(_)
            | sql::Value::Integer(_)
            | sql::Value::Null => Err(sql::Error {
                code: None,
                message: Some(format!(
                    "sql: invalid type `{:?}` for address",
                    value.kind()
                )),
            }),
        }
    }
}

impl sql::BindableWithIndex for &Address {
    fn bind<I: sql::ParameterIndex>(self, stmt: &mut sql::Statement<'_>, i: I) -> sql::Result<()> {
        self.to_string().bind(stmt, i)
    }
}

impl TryFrom<&Value> for UserAgent {
    type Error = sql::Error;

    fn try_from(value: &Value) -> Result<Self, Self::Error> {
        match value {
            Value::String(ua) => UserAgent::from_str(ua).map_err(|e| sql::Error {
                code: None,
                message: Some(e.to_string()),
            }),
            Value::Binary(_) | Value::Float(_) | Value::Integer(_) | Value::Null => {
                Err(sql::Error {
                    code: None,
                    message: Some(format!(
                        "sql: invalid type `{:?}` for user-agent",
                        value.kind()
                    )),
                })
            }
        }
    }
}
