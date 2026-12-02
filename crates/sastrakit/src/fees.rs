//! Fee resources (roadmap phases 13, 14): dues → `fee_dues`, collections → `payment_receipts`.
//!
//! * [`FeeDues`] on the **student** portal reads the dues index (`accounts/FeedueIndex.jsp`),
//!   then the due page of every institution tab it lists (`accounts/Feedue.jsp?arg=N`: SASTRA,
//!   Hostel, SRC, Chennai Campus), and merges them into one row set. Any failed tab fails the
//!   whole resource, so a failure never clears stored dues of the tabs that did load. On the
//!   **parent** portal (no `Feedue*.jsp` pages) it reads resource 20, one table with an
//!   `Institution` column.
//! * [`PaymentReceipts`] reads the fee collections page (resource 12, both portals).
//!
//! Identity (see the opennet fees spec):
//! * a demand's key is `<source>:<normalised title>:s<semester>:<ordinal>`. Never the amount
//!   or the date. The student page also carries a portal due id, but the parent page does not,
//!   so the id is **not** used: keys must be the same whichever portal served the sync, or a
//!   fallback would look like "every fee cleared + every fee new".
//! * the collections page has no receipt number, so a receipt's id is `c-` + a hash of
//!   date + amount + institution + normalised particulars + semester + ordinal.

use crate::registry::PortalResource;
use async_trait::async_trait;
use chrono::NaiveDate;
use sastrakit_storage::{
    content_hash, ChangeSet, FeeDueRow, ReceiptRow, Resource, Store, StudentId,
};
use std::collections::HashMap;
use swi_core::{FetchResult, PortalKind, Session};
use swi_portal::{
    modules::{
        fee_collections::{self, FeeCollection},
        fee_due::{self, FeeDue, FeeDueTab, FeeInstitution},
        fee_due_resource::{self, ResourceFeeDue},
    },
    PortalClient,
};

/// Status written for every demand. The portal shows no processing / waived state on the due
/// page so far (see `docs/scraper-roadmap.md` §9).
const PENDING: &str = "pending";

/// One demand, whichever portal page it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Demand {
    /// Normalised institution (`sastra`, `hostel`, ...).
    source: String,
    title: String,
    semester: Option<u32>,
    amount_paise: i64,
    due_date: Option<NaiveDate>,
}

impl Demand {
    fn from_tab(tab: &FeeDueTab, due: FeeDue) -> Self {
        Self {
            source: tab_source(tab),
            title: due.fee_details,
            semester: due.semester,
            amount_paise: due.amount_paise.value,
            due_date: due.due_date.map(|d| d.value),
        }
    }

    fn from_resource(due: ResourceFeeDue) -> Self {
        Self {
            source: institution_source(&due.institution),
            title: due.particulars,
            semester: due.semester,
            amount_paise: due.amount_paise.value,
            due_date: due.due_date.map(|d| d.value),
        }
    }
}

/// Fee dues from every institution tab (student) or resource 20 (parent).
pub(crate) struct FeeDues;

#[async_trait]
impl PortalResource for FeeDues {
    type Output = Vec<Demand>;
    type Rows = Vec<FeeDueRow>;

    fn resource(&self) -> Resource {
        Resource::FeeDues
    }

    async fn fetch(
        &self,
        client: &PortalClient,
        session: &Session,
    ) -> swi_core::Result<FetchResult<Self::Output>> {
        if client.kind() == PortalKind::Parent {
            return Ok(fee_due_resource::fetch(client, session)
                .await?
                .map(|rows| rows.into_iter().map(Demand::from_resource).collect()));
        }
        let tabs = match fee_due::fetch_index(client, session).await? {
            FetchResult::Fresh(tabs) => tabs,
            FetchResult::Empty => return Ok(FetchResult::Empty),
            FetchResult::Failed { error, .. } => return Ok(FetchResult::failed(error)),
        };
        let mut pages = Vec::with_capacity(tabs.len());
        for tab in tabs {
            let result = fee_due::fetch(client, session, &tab).await?;
            pages.push((tab, result));
        }
        Ok(merge_tabs(pages))
    }

    fn to_rows(&self, output: Self::Output) -> Self::Rows {
        due_rows(output)
    }

    fn write(
        &self,
        store: &Store,
        student: StudentId,
        rows: &Self::Rows,
        content_hash: &str,
    ) -> sastrakit_storage::Result<ChangeSet> {
        store.replace_fee_dues(student, rows, content_hash)
    }
}

/// Fee collections (payment history).
pub(crate) struct PaymentReceipts;

#[async_trait]
impl PortalResource for PaymentReceipts {
    type Output = Vec<FeeCollection>;
    type Rows = Vec<ReceiptRow>;

    fn resource(&self) -> Resource {
        Resource::PaymentReceipts
    }

    async fn fetch(
        &self,
        client: &PortalClient,
        session: &Session,
    ) -> swi_core::Result<FetchResult<Self::Output>> {
        fee_collections::fetch(client, session).await
    }

    fn to_rows(&self, output: Self::Output) -> Self::Rows {
        receipt_rows(output)
    }

    fn write(
        &self,
        store: &Store,
        student: StudentId,
        rows: &Self::Rows,
        content_hash: &str,
    ) -> sastrakit_storage::Result<ChangeSet> {
        store.replace_payment_receipts(student, rows, content_hash)
    }
}

/// Combine per-tab results: the first failure wins; all-empty is `Empty`.
fn merge_tabs(pages: Vec<(FeeDueTab, FetchResult<Vec<FeeDue>>)>) -> FetchResult<Vec<Demand>> {
    let mut out = Vec::new();
    for (tab, result) in pages {
        match result {
            FetchResult::Fresh(rows) => {
                out.extend(rows.into_iter().map(|d| Demand::from_tab(&tab, d)));
            }
            FetchResult::Empty => {}
            FetchResult::Failed { error, .. } => return FetchResult::failed(error),
        }
    }
    if out.is_empty() {
        FetchResult::Empty
    } else {
        FetchResult::Fresh(out)
    }
}

/// `source` of a tab: the institution name, or `arg_<N>` for a tab this crate does not know.
fn tab_source(tab: &FeeDueTab) -> String {
    tab.institution
        .map_or_else(|| format!("arg_{}", tab.arg), |i| i.as_str().to_owned())
}

/// `source` of a collections row from its `Institution` text.
fn institution_source(text: &str) -> String {
    let t = normalise(text);
    match t.as_str() {
        "sastra" => FeeInstitution::Sastra.as_str().to_owned(),
        "students home" | "hostel" => FeeInstitution::Hostel.as_str().to_owned(),
        "src" => FeeInstitution::Src.as_str().to_owned(),
        _ if t.contains("chennai") => FeeInstitution::ChennaiCampus.as_str().to_owned(),
        _ => t
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect(),
    }
}

/// Category for the app (tuition / hostel / mess / exam / other) from the fee title, with
/// the hostel source as a fallback.
fn category(title: &str, source: &str) -> &'static str {
    let t = normalise(title);
    if t.contains("mess") {
        "mess"
    } else if t.contains("hostel") || t.contains("lodging") {
        "hostel"
    } else if t.contains("exam") {
        "exam"
    } else if t.contains("tuition") {
        "tuition"
    } else if source == FeeInstitution::Hostel.as_str() {
        "hostel"
    } else {
        "other"
    }
}

/// Trimmed, case-folded, whitespace collapsed.
fn normalise(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Ordinal of `key` among the keys seen so far (0 for the first occurrence).
fn ordinal(seen: &mut HashMap<String, u32>, key: String) -> u32 {
    let n = seen.entry(key).or_insert(0);
    let out = *n;
    *n += 1;
    out
}

fn due_rows(demands: Vec<Demand>) -> Vec<FeeDueRow> {
    let mut seen = HashMap::new();
    demands
        .into_iter()
        .map(|d| {
            let base = format!(
                "{}:{}:s{}",
                d.source,
                normalise(&d.title),
                d.semester.map_or_else(String::new, |s| s.to_string())
            );
            let n = ordinal(&mut seen, base.clone());
            FeeDueRow {
                demand_key: format!("{base}:{n}"),
                category: Some(category(&d.title, &d.source).to_owned()),
                source: Some(d.source),
                fee_type: d.title,
                academic_year: None,
                amount_paise: d.amount_paise,
                paid_paise: None,
                due_date: d.due_date,
                status: Some(PENDING.to_owned()),
                semester: d.semester.map(i64::from),
            }
        })
        .collect()
}

fn receipt_rows(rows: Vec<FeeCollection>) -> Vec<ReceiptRow> {
    let mut seen = HashMap::new();
    rows.into_iter()
        .map(|c| {
            let source = institution_source(&c.institution);
            let paid_on = c.collected_on.map(|d| d.value);
            let identity = (
                paid_on.map(|d| d.to_string()),
                c.amount_paise.value,
                source.clone(),
                normalise(&c.particulars),
                c.semester,
            );
            let n = ordinal(&mut seen, format!("{identity:?}"));
            let digest = content_hash(&(identity, n)).unwrap_or_default();
            ReceiptRow {
                receipt_no: format!("c-{}", &digest[..digest.len().min(16)]),
                paid_on,
                category: Some(category(&c.particulars, &source).to_owned()),
                source: Some(source),
                fee_type: Some(c.particulars),
                mode: None,
                amount_paise: c.amount_paise.value,
                semester: c.semester.map(i64::from),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;
    use swi_core::{Error, Raw};

    fn tab(arg: u32) -> FeeDueTab {
        FeeDueTab {
            arg,
            label: format!("Tab {arg}"),
            institution: FeeInstitution::from_arg(arg),
        }
    }

    fn due(id: Option<&str>, title: &str, paise: i64) -> FeeDue {
        FeeDue {
            semester: Some(2),
            fee_details: title.into(),
            due_date: Some(Raw::new(
                "01-01-2027",
                NaiveDate::from_ymd_opt(2027, 1, 1).unwrap(),
            )),
            amount_paise: Raw::new("x", paise),
            due_id: id.map(Into::into),
            payable: Some(true),
        }
    }

    fn collection(inst: &str, part: &str, paise: i64) -> FeeCollection {
        FeeCollection {
            semester: Some(1),
            institution: inst.into(),
            particulars: part.into(),
            amount_paise: Raw::new("x", paise),
            collected_on: Some(Raw::new(
                "05-07-2025",
                NaiveDate::from_ymd_opt(2025, 7, 5).unwrap(),
            )),
        }
    }

    fn student(pages: Vec<(FeeDueTab, Vec<FeeDue>)>) -> Vec<Demand> {
        match merge_tabs(
            pages
                .into_iter()
                .map(|(t, d)| (t, FetchResult::Fresh(d)))
                .collect(),
        ) {
            FetchResult::Fresh(d) => d,
            other => panic!("unexpected {other:?}"),
        }
    }

    fn parent(inst: &str, title: &str, paise: i64) -> Demand {
        Demand::from_resource(ResourceFeeDue {
            semester: Some(2),
            institution: inst.into(),
            particulars: title.into(),
            amount_paise: Raw::new("x", paise),
            due_date: None,
        })
    }

    #[test]
    fn demand_keys_never_hold_the_amount_or_id() {
        let rows = due_rows(student(vec![
            (tab(1), vec![due(Some("77"), "Tuition Fees", 100)]),
            (
                tab(2),
                vec![
                    due(None, "Mess  Fee", 5),
                    due(None, "mess fee", 6),
                    due(None, "Lodging", 7),
                ],
            ),
            (tab(9), vec![due(None, "Bus", 8)]),
        ]));
        assert_eq!(rows[0].demand_key, "sastra:tuition fees:s2:0");
        assert_eq!(rows[0].source.as_deref(), Some("sastra"));
        assert_eq!(rows[0].category.as_deref(), Some("tuition"));
        assert_eq!(rows[0].semester, Some(2));
        assert_eq!(rows[0].status.as_deref(), Some("pending"));
        assert_eq!(
            rows[0].due_date,
            Some(NaiveDate::from_ymd_opt(2027, 1, 1).unwrap())
        );
        assert_eq!(rows[1].demand_key, "hostel:mess fee:s2:0");
        assert_eq!(rows[2].demand_key, "hostel:mess fee:s2:1");
        assert_eq!(rows[1].category.as_deref(), Some("mess"));
        assert_eq!(rows[3].category.as_deref(), Some("hostel"));
        assert_eq!(rows[4].source.as_deref(), Some("arg_9"));
        assert_eq!(rows[4].category.as_deref(), Some("other"));
        // A revised amount keeps the key.
        let again = due_rows(student(vec![(
            tab(1),
            vec![due(Some("78"), "Tuition  Fees", 999)],
        )]));
        assert_eq!(again[0].demand_key, rows[0].demand_key);
    }

    #[test]
    fn parent_and_student_give_the_same_keys() {
        let s = due_rows(student(vec![
            (tab(1), vec![due(Some("1"), "Tuition Fees", 100)]),
            (tab(2), vec![due(Some("2"), "Mess Fee", 5)]),
        ]));
        let p = due_rows(vec![
            parent("SASTRA", "Tuition Fees", 100),
            parent("STUDENTS HOME", "Mess Fee", 5),
        ]);
        let keys = |r: &[FeeDueRow]| r.iter().map(|x| x.demand_key.clone()).collect::<Vec<_>>();
        assert_eq!(keys(&s), keys(&p));
        assert_eq!(p[1].source.as_deref(), Some("hostel"));
        assert_eq!(p[1].category.as_deref(), Some("mess"));
    }

    #[test]
    fn receipts_get_deterministic_distinct_ids() {
        let page = || {
            vec![
                collection("SASTRA", "Examination Fees", 100),
                collection("STUDENTS HOME", "Mess Fee Aug/2025", 200),
                collection("STUDENTS HOME", "Mess Fee Aug/2025", 200),
            ]
        };
        let rows = receipt_rows(page());
        assert_eq!(rows, receipt_rows(page()));
        assert_ne!(rows[1].receipt_no, rows[2].receipt_no);
        assert!(rows[0].receipt_no.starts_with("c-") && rows[0].receipt_no.len() == 18);
        assert_eq!(rows[0].category.as_deref(), Some("exam"));
        assert_eq!(rows[1].source.as_deref(), Some("hostel"));
        assert_eq!(rows[1].category.as_deref(), Some("mess"));
        assert_eq!(rows[1].semester, Some(1));
    }

    #[test]
    fn a_failed_tab_fails_the_merge() {
        let ok = (tab(1), FetchResult::Fresh(vec![due(Some("1"), "T", 1)]));
        let empty = (tab(2), FetchResult::Empty);
        assert!(matches!(
            merge_tabs(vec![ok.clone(), empty.clone()]),
            FetchResult::Fresh(v) if v.len() == 1
        ));
        assert_eq!(merge_tabs(vec![empty.clone()]), FetchResult::Empty);
        let failed = (tab(4), FetchResult::failed(Error::SessionExpired));
        assert!(matches!(
            merge_tabs(vec![ok, empty, failed]),
            FetchResult::Failed {
                error: Error::SessionExpired,
                ..
            }
        ));
    }
}
