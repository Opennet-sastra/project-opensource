use crate::Error;

/// A value together with the exact text it was parsed from.
///
/// Used selectively for key fields (marks, dates, grades) so apps can show or re-parse what the
/// portal literally said.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Raw<T> {
    /// Original portal text, trimmed but otherwise untouched.
    pub raw: String,
    /// Parsed value.
    pub value: T,
}

impl<T> Raw<T> {
    /// Pair a raw string with its parsed value.
    pub fn new(raw: impl Into<String>, value: T) -> Self {
        Self {
            raw: raw.into(),
            value,
        }
    }
}

/// Outcome of fetching one module.
///
/// A failure is never presented as empty data, and partial data survives a failure.
///
/// Serializes adjacently tagged: `{"status":"Fresh","data":...}`, `{"status":"Empty"}`,
/// `{"status":"Failed","data":{"error":...,"partial":...}}`.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(tag = "status", content = "data")]
#[must_use]
pub enum FetchResult<T> {
    /// Data was fetched and parsed.
    Fresh(T),
    /// The page is valid but the portal has no rows for this student.
    Empty,
    /// The fetch failed; `partial` holds whatever was parsed before the failure.
    Failed {
        /// What went wrong.
        error: Error,
        /// Successfully parsed pieces, if any.
        partial: Option<T>,
    },
}

impl<T> FetchResult<T> {
    /// A failure with no partial data.
    pub fn failed(error: Error) -> Self {
        Self::Failed {
            error,
            partial: None,
        }
    }

    /// True for [`FetchResult::Fresh`].
    pub fn is_fresh(&self) -> bool {
        matches!(self, Self::Fresh(_))
    }

    /// The error, if this is a failure.
    pub fn error(&self) -> Option<&Error> {
        match self {
            Self::Failed { error, .. } => Some(error),
            _ => None,
        }
    }

    /// Transform the data in `Fresh` and in any partial result.
    pub fn map<U>(self, mut f: impl FnMut(T) -> U) -> FetchResult<U> {
        match self {
            Self::Fresh(v) => FetchResult::Fresh(f(v)),
            Self::Empty => FetchResult::Empty,
            Self::Failed { error, partial } => FetchResult::Failed {
                error,
                partial: partial.map(f),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failure_keeps_partial_and_is_not_empty() {
        let r = FetchResult::Failed {
            error: Error::SessionExpired,
            partial: Some(vec![1, 2]),
        };
        let mapped = r.map(|v| v.len());
        assert_eq!(
            mapped,
            FetchResult::Failed {
                error: Error::SessionExpired,
                partial: Some(2)
            }
        );
        assert_ne!(mapped, FetchResult::Empty);
    }
}
