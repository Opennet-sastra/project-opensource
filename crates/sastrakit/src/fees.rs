//! Fee resources (roadmap phases 13, 14): dues → `fee_dues`, collections → `payment_receipts`.
//!
//! * [`FeeDuesTab`]: one resource per synced institution tab, `FeeDuesSastra` (`arg=1`) and
//!   `FeeDuesHostel` (`arg=2`). On the **student** portal each reads only its own
//!   `accounts/Feedue.jsp?arg=N` (the index page is not needed). On the **parent** portal (no
//!   `Feedue*.jsp` pages) each reads resource 20, one table with an `Institution` column, and
//!   keeps only its own institution's rows (`SASTRA`; `STUDENTS HOME` / `HOSTEL`). Each tab
//!   fails on its own (its stored dues are kept, the other tab still updates) and writes only
//!   its own `fee_dues.source` rows. The SRC (`arg=4`) and Chennai Campus (`arg=7`) tabs belong
//!   to other campuses and are not synced (owner decision); rows of any other institution are
//!   ignored.
//! * [`PaymentReceipts`] reads the fee collections page (resource 12, both portals) and, on the
//!   student portal, the fee receipts page (resource 39), which has the real receipt numbers.
//!   See [`merge_receipts`] for how the two are combined.
//!
//! Identity (see the opennet fees spec):
//! * a demand's key is `<source>:<normalised title>:s<semester>:<ordinal>`. Never the amount
//!   or the date. The student page also carries a portal due id, but the parent page does not,
//!   so the id is **not** used: keys must be the same whichever portal served the sync, or a
//!   fallback would look like "every fee cleared + every fee new".
//! * the collections page has no receipt number, so a collection row's id is `c-` + a hash of
//!   date + amount + institution + normalised particulars + semester + ordinal. Where a row is
//!   matched to a receipt of resource 39, the receipt (with its real number) replaces it.

use crate::registry::PortalResource;
use async_trait::async_trait;
use chrono::NaiveDate;
use sastrakit_storage::{
    content_hash, ChangeSet, FeeDueRow, ReceiptRow, Resource, Store, StudentId,
};
use std::collections::HashMap;
use swi_core::{Error as PortalError, FetchResult, PortalKind, Session};
use swi_portal::{
    modules::{
        fee_collections::{self, FeeCollection},
        fee_due::{self, FeeDue, FeeInstitution},
        fee_due_resource::{self, ResourceFeeDue},
        fee_receipts::{self, FeeReceipt},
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
    fn from_due(institution: FeeInstitution, due: FeeDue) -> Self {
        Self {
            source: institution.as_str().to_owned(),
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

/// Fee dues of one institution tab: its own `Feedue.jsp?arg=N` (student) or its rows of
/// resource 20 (parent).
pub(crate) struct FeeDuesTab(pub(crate) FeeInstitution);

impl FeeDuesTab {
    /// The synced tabs: SASTRA and Hostel. SRC (`arg=4`) and Chennai Campus (`arg=7`) belong to
    /// other campuses and are left out by owner decision (their pages stay parser-only).
    pub(crate) fn all() -> impl Iterator<Item = FeeDuesTab> {
        [FeeInstitution::Sastra, FeeInstitution::Hostel]
            .into_iter()
            .map(FeeDuesTab)
    }
}

#[async_trait]
impl PortalResource for FeeDuesTab {
    type Output = Vec<Demand>;
    type Rows = Vec<FeeDueRow>;

    fn resource(&self) -> Resource {
        Resource::fee_dues_for_source(self.0.as_str())
            .expect("every known institution has a fee-due resource")
    }

    async fn fetch(
        &self,
        client: &PortalClient,
        session: &Session,
    ) -> swi_core::Result<FetchResult<Self::Output>> {
        let institution = self.0;
        if client.kind() == PortalKind::Parent {
            let page = fee_due_resource::fetch(client, session).await?;
            return Ok(match page {
                FetchResult::Fresh(rows) => parent_rows(institution, rows),
                FetchResult::Empty => FetchResult::Empty,
                FetchResult::Failed { error, .. } => FetchResult::failed(error),
            });
        }
        Ok(fee_due::fetch_institution(client, session, institution)
            .await?
            .map(|rows| {
                rows.into_iter()
                    .map(|d| Demand::from_due(institution, d))
                    .collect()
            }))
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
        store.replace_fee_dues(student, self.resource(), rows, content_hash)
    }
}

/// The resource-20 rows of `institution` (none of them is `Empty`).
fn parent_rows(institution: FeeInstitution, rows: Vec<ResourceFeeDue>) -> FetchResult<Vec<Demand>> {
    let mine: Vec<Demand> = rows
        .into_iter()
        .map(Demand::from_resource)
        .filter(|d| d.source == institution.as_str())
        .collect();
    if mine.is_empty() {
        FetchResult::Empty
    } else {
        FetchResult::Fresh(mine)
    }
}

/// The pages behind `payment_receipts`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct PaymentSources {
    /// Resource 12 rows (one per fee head).
    collections: Vec<FeeCollection>,
    /// Resource 39 rows (one per receipt); `None` when not available (parent portal, or the
    /// page failed).
    receipts: Option<Vec<FeeReceipt>>,
}

/// Fee collections (payment history) + fee receipts.
pub(crate) struct PaymentReceipts;

#[async_trait]
impl PortalResource for PaymentReceipts {
    type Output = PaymentSources;
    type Rows = Vec<ReceiptRow>;

    fn resource(&self) -> Resource {
        Resource::PaymentReceipts
    }

    async fn fetch(
        &self,
        client: &PortalClient,
        session: &Session,
    ) -> swi_core::Result<FetchResult<Self::Output>> {
        let collections = fee_collections::fetch(client, session).await?;
        let receipts = if client.kind() == PortalKind::Parent {
            None // resource 39 is "contact admin office" there
        } else {
            Some(fee_receipts::fetch(client, session).await?)
        };
        Ok(combine_payment_pages(collections, receipts))
    }

    fn to_rows(&self, output: Self::Output) -> Self::Rows {
        merge_receipts(output)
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

/// Combine resource 12 and (student portal) resource 39:
///
/// * a failed collections page fails the resource, as before;
/// * a session expiry on the receipts page fails it too (so the engine re-logs in);
/// * any other receipts failure falls back to collections only (synthetic ids);
/// * both empty → `Empty`.
pub(crate) fn combine_payment_pages(
    collections: FetchResult<Vec<FeeCollection>>,
    receipts: Option<FetchResult<Vec<FeeReceipt>>>,
) -> FetchResult<PaymentSources> {
    let collections = match collections {
        FetchResult::Fresh(v) => v,
        FetchResult::Empty => Vec::new(),
        FetchResult::Failed { error, .. } => return FetchResult::failed(error),
    };
    let receipts = match receipts {
        Some(FetchResult::Fresh(v)) => Some(v),
        Some(FetchResult::Empty) => Some(Vec::new()),
        Some(FetchResult::Failed {
            error: PortalError::SessionExpired,
            ..
        }) => return FetchResult::failed(PortalError::SessionExpired),
        // Not requested (parent portal), or failed otherwise: collections only.
        None | Some(FetchResult::Failed { .. }) => None,
    };
    if collections.is_empty() && receipts.as_ref().is_none_or(Vec::is_empty) {
        return FetchResult::Empty;
    }
    FetchResult::Fresh(PaymentSources {
        collections,
        receipts,
    })
}

/// Most collection rows tried as one receipt's fee heads (subsets are enumerated).
const MAX_HEADS: usize = 16;

/// Whitespace removed, case-folded: receipts sometimes run two heads together without a space.
fn squash(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Rows for `payment_receipts`.
///
/// Without resource 39, one synthetic-id row per collection row ([`receipt_rows`]).
///
/// With it, one row per **receipt** (real `receipt_no`, its date, particulars and amount), plus
/// synthetic rows for collection heads no receipt accounts for. A receipt is matched to the
/// collection rows of the same date whose particulars occur in the receipt's particulars and
/// whose amounts sum to the receipt amount (preferring a set whose particulars together are
/// exactly as long as the receipt's; receipts with shorter particulars are matched first). A
/// date's lone unmatched receipt takes all its remaining heads when the amounts agree. Heads
/// left over on a date whose receipt total equals its collection total are covered by those
/// receipts and dropped (no double counting); otherwise they are kept. A receipt's `source`
/// and `semester` come from its heads when they agree; its `category` from its particulars.
///
/// This loses the per-head breakdown of multi-head receipts; the receipt is the unit the
/// portal (and a bank statement) shows.
pub(crate) fn merge_receipts(sources: PaymentSources) -> Vec<ReceiptRow> {
    let Some(receipts) = sources.receipts else {
        return receipt_rows(sources.collections);
    };
    let cols = sources.collections;
    let col_date = |ci: usize| cols[ci].collected_on.as_ref().map(|d| d.value);
    let receipt_date = |ri: usize| receipts[ri].date.as_ref().map(|d| d.value);
    let mut used = vec![false; cols.len()];
    let mut heads: Vec<Option<Vec<usize>>> = vec![None; receipts.len()];

    let mut order: Vec<usize> = (0..receipts.len()).collect();
    order.sort_by_key(|&ri| (squash(&receipts[ri].particulars).len(), ri));
    for &ri in &order {
        let Some(date) = receipt_date(ri) else {
            continue;
        };
        let text = squash(&receipts[ri].particulars);
        let candidates: Vec<usize> = (0..cols.len())
            .filter(|&ci| !used[ci] && col_date(ci) == Some(date))
            .filter(|&ci| text.contains(&squash(&cols[ci].particulars)))
            .collect();
        let amount = receipts[ri].amount_paise.value;
        if let Some(set) = subset_for(&cols, &candidates, amount, text.len()) {
            for &ci in &set {
                used[ci] = true;
            }
            heads[ri] = Some(set);
        }
    }

    // Per date: a lone unmatched receipt takes the rest; leftovers covered by equal totals go.
    let mut dates: Vec<NaiveDate> = (0..receipts.len()).filter_map(receipt_date).collect();
    dates.sort_unstable();
    dates.dedup();
    let mut dropped = vec![false; cols.len()];
    for date in dates {
        let rest: Vec<usize> = (0..cols.len())
            .filter(|&ci| !used[ci] && col_date(ci) == Some(date))
            .collect();
        let open: Vec<usize> = (0..receipts.len())
            .filter(|&ri| heads[ri].is_none() && receipt_date(ri) == Some(date))
            .collect();
        let rest_sum: i64 = rest.iter().map(|&ci| cols[ci].amount_paise.value).sum();
        if let [ri] = open[..] {
            if !rest.is_empty() && rest_sum == receipts[ri].amount_paise.value {
                for &ci in &rest {
                    used[ci] = true;
                }
                heads[ri] = Some(rest);
                continue;
            }
        }
        let receipt_total: i64 = (0..receipts.len())
            .filter(|&ri| receipt_date(ri) == Some(date))
            .map(|ri| receipts[ri].amount_paise.value)
            .sum();
        let col_total: i64 = (0..cols.len())
            .filter(|&ci| col_date(ci) == Some(date))
            .map(|ci| cols[ci].amount_paise.value)
            .sum();
        if receipt_total == col_total {
            for ci in rest {
                dropped[ci] = true;
            }
        }
    }

    let mut out = Vec::with_capacity(receipts.len());
    let mut numbers: HashMap<String, u32> = HashMap::new();
    for (r, set) in receipts.iter().zip(&heads) {
        let matched: Vec<&FeeCollection> = set.iter().flatten().map(|&ci| &cols[ci]).collect();
        let source = unanimous(matched.iter().map(|c| institution_source(&c.institution)));
        let semester = unanimous(matched.iter().map(|c| c.semester)).flatten();
        let n = ordinal(&mut numbers, r.receipt_no.clone());
        out.push(ReceiptRow {
            receipt_no: if n == 0 {
                r.receipt_no.clone()
            } else {
                format!("{}#{}", r.receipt_no, n + 1)
            },
            paid_on: r.date.as_ref().map(|d| d.value),
            fee_type: Some(r.particulars.clone()),
            mode: None,
            amount_paise: r.amount_paise.value,
            category: Some(category(&r.particulars, source.as_deref().unwrap_or("")).to_owned()),
            source,
            semester: semester.map(i64::from),
        });
    }
    let leftovers: Vec<FeeCollection> = cols
        .iter()
        .enumerate()
        .filter(|(ci, _)| !used[*ci] && !dropped[*ci])
        .map(|(_, c)| c.clone())
        .collect();
    out.extend(receipt_rows(leftovers));
    out
}

/// The single value of `items`, or `None` when empty or they differ.
fn unanimous<T: PartialEq>(items: impl IntoIterator<Item = T>) -> Option<T> {
    let mut it = items.into_iter();
    let first = it.next()?;
    it.all(|x| x == first).then_some(first)
}

/// Indices (into `cols`) of a subset of `candidates` whose amounts sum to `amount`: the
/// smallest such subset whose squashed particulars total `text_len` characters, else the
/// smallest one with the right sum. `None` when there is none or too many candidates.
fn subset_for(
    cols: &[FeeCollection],
    candidates: &[usize],
    amount: i64,
    text_len: usize,
) -> Option<Vec<usize>> {
    if candidates.is_empty() || candidates.len() > MAX_HEADS {
        return None;
    }
    let mut masks: Vec<u32> = (1..(1u32 << candidates.len())).collect();
    masks.sort_by_key(|m| (m.count_ones(), *m));
    let mut fallback = None;
    for m in masks {
        let set: Vec<usize> = (0..candidates.len())
            .filter(|b| m & (1 << b) != 0)
            .map(|b| candidates[b])
            .collect();
        let sum: i64 = set.iter().map(|&ci| cols[ci].amount_paise.value).sum();
        if sum != amount {
            continue;
        }
        let len: usize = set
            .iter()
            .map(|&ci| squash(&cols[ci].particulars).len())
            .sum();
        if len == text_len {
            return Some(set);
        }
        fallback.get_or_insert(set);
    }
    fallback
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

    fn tab(arg: u32) -> FeeInstitution {
        FeeInstitution::from_arg(arg).unwrap()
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

    fn student(pages: Vec<(FeeInstitution, Vec<FeeDue>)>) -> Vec<Demand> {
        pages
            .into_iter()
            .flat_map(|(t, d)| d.into_iter().map(move |d| Demand::from_due(t, d)))
            .collect()
    }

    fn resource_due(inst: &str, title: &str) -> ResourceFeeDue {
        ResourceFeeDue {
            semester: Some(2),
            institution: inst.into(),
            particulars: title.into(),
            amount_paise: Raw::new("x", 1),
            due_date: None,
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
            (tab(7), vec![due(None, "Bus", 8)]),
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
        assert_eq!(rows[4].source.as_deref(), Some("chennai_campus"));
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

    fn on(day: u32, inst: &str, part: &str, paise: i64) -> FeeCollection {
        FeeCollection {
            collected_on: Some(Raw::new(
                "x",
                NaiveDate::from_ymd_opt(2030, 1, day).unwrap(),
            )),
            ..collection(inst, part, paise)
        }
    }

    fn receipt(no: &str, day: u32, part: &str, paise: i64) -> FeeReceipt {
        FeeReceipt {
            receipt_no: no.into(),
            date: Some(Raw::new(
                "x",
                NaiveDate::from_ymd_opt(2030, 1, day).unwrap(),
            )),
            particulars: part.into(),
            amount_paise: Raw::new("x", paise),
            print_kind: Some(1),
        }
    }

    #[test]
    fn receipts_replace_their_collection_rows() {
        let collections = vec![
            on(5, "STUDENTS HOME", "Mess Fee Jan/2030", 300),
            on(5, "STUDENTS HOME", "Breakage Fine Jan/2030", 20),
            on(5, "STUDENTS HOME", "Mess Fee Feb/2030", 300),
            on(9, "SASTRA", "Tuition Fees", 1000),
            on(9, "SASTRA", "Sports & Games", 50),
            on(12, "SASTRA", "Examination Fees", 70),
        ];
        let receipts = vec![
            // Two heads run together without a space.
            receipt("9001", 5, "Breakage Fine Jan/2030Mess Fee Jan/2030", 320),
            receipt("9002", 5, "Mess Fee Feb/2030", 300),
            receipt("9003", 9, "Sports & Games Tuition Fees", 1050),
        ];
        let rows = merge_receipts(PaymentSources {
            collections: collections.clone(),
            receipts: Some(receipts),
        });
        let nos: Vec<_> = rows.iter().map(|r| r.receipt_no.as_str()).collect();
        assert_eq!(&nos[..3], ["9001", "9002", "9003"]);
        assert_eq!(rows.len(), 4, "exam fee has no receipt and stays synthetic");
        assert!(rows[3].receipt_no.starts_with("c-"));
        assert_eq!(rows[3].category.as_deref(), Some("exam"));
        assert_eq!(rows[0].amount_paise, 320);
        assert_eq!(rows[0].source.as_deref(), Some("hostel"));
        assert_eq!(rows[0].category.as_deref(), Some("mess"));
        assert_eq!(rows[0].semester, Some(1));
        assert_eq!(rows[2].source.as_deref(), Some("sastra"));
        assert_eq!(rows[2].category.as_deref(), Some("tuition"));
        let total = |r: &[ReceiptRow]| r.iter().map(|x| x.amount_paise).sum::<i64>();
        assert_eq!(
            total(&rows),
            collections
                .iter()
                .map(|c| c.amount_paise.value)
                .sum::<i64>()
        );
        // Without receipts: the old synthetic rows, one per collection row.
        let plain = merge_receipts(PaymentSources {
            collections: collections.clone(),
            receipts: None,
        });
        assert_eq!(plain, receipt_rows(collections));
    }

    #[test]
    fn unmatched_heads_on_a_fully_receipted_date_are_not_double_counted() {
        // The receipt's text does not name the heads, but the date's totals agree.
        let collections = vec![
            on(5, "SASTRA", "Head A", 100),
            on(5, "SASTRA", "Head B", 50),
        ];
        let one = merge_receipts(PaymentSources {
            collections: collections.clone(),
            receipts: Some(vec![receipt("1", 5, "Something else", 150)]),
        });
        assert_eq!(one.len(), 1, "lone receipt takes the date's heads");
        assert_eq!(one[0].source.as_deref(), Some("sastra"));
        let two = merge_receipts(PaymentSources {
            collections: collections.clone(),
            receipts: Some(vec![
                receipt("1", 5, "Something", 120),
                receipt("2", 5, "Other", 30),
            ]),
        });
        assert_eq!(two.len(), 2, "covered heads are dropped");
        assert_eq!(two[0].source, None);
        // Totals disagree: heads are kept.
        let kept = merge_receipts(PaymentSources {
            collections,
            receipts: Some(vec![
                receipt("1", 5, "Something", 10),
                receipt("2", 5, "x", 1),
            ]),
        });
        assert_eq!(kept.len(), 4);
    }

    #[test]
    fn repeated_receipt_numbers_stay_unique() {
        let rows = merge_receipts(PaymentSources {
            collections: vec![],
            receipts: Some(vec![receipt("7", 1, "A", 1), receipt("7", 2, "B", 2)]),
        });
        assert_eq!(rows[0].receipt_no, "7");
        assert_eq!(rows[1].receipt_no, "7#2");
    }

    #[test]
    fn combining_payment_pages() {
        let layout = || Error::LayoutChanged {
            page: "p".into(),
            detail: "d".into(),
        };
        let c = || FetchResult::Fresh(vec![collection("SASTRA", "T", 1)]);
        assert!(matches!(
            combine_payment_pages(FetchResult::failed(layout()), None),
            FetchResult::Failed { .. }
        ));
        assert!(matches!(
            combine_payment_pages(c(), Some(FetchResult::failed(Error::SessionExpired))),
            FetchResult::Failed {
                error: Error::SessionExpired,
                ..
            }
        ));
        let FetchResult::Fresh(s) = combine_payment_pages(c(), Some(FetchResult::failed(layout())))
        else {
            panic!("fallback to collections");
        };
        assert!(s.receipts.is_none());
        assert_eq!(
            combine_payment_pages(FetchResult::Empty, Some(FetchResult::Empty)),
            FetchResult::Empty
        );
        assert_eq!(
            combine_payment_pages(FetchResult::Empty, None),
            FetchResult::Empty
        );
    }

    #[test]
    fn each_tab_is_its_own_resource() {
        let resources: Vec<Resource> = FeeDuesTab::all().map(|t| t.resource()).collect();
        assert_eq!(resources, Resource::FEE_DUES);
        for t in FeeDuesTab::all() {
            assert_eq!(t.resource().fee_due_source(), Some(t.0.as_str()));
        }
    }

    #[test]
    fn parent_rows_keep_only_their_institution() {
        let page = || {
            vec![
                resource_due("SASTRA", "Tuition Fees"),
                resource_due("STUDENTS HOME", "Mess Fee"),
                resource_due("SASTRA", "Exam Fee"),
                resource_due("Some New Campus", "Bus"),
            ]
        };
        let FetchResult::Fresh(sastra) = parent_rows(tab(1), page()) else {
            panic!("expected Fresh");
        };
        assert_eq!(sastra.len(), 2);
        assert!(sastra.iter().all(|d| d.source == "sastra"));
        let FetchResult::Fresh(hostel) = parent_rows(tab(2), page()) else {
            panic!("expected Fresh");
        };
        assert_eq!(hostel.len(), 1);
        // No rows of this institution: an empty tab, not a failure.
        assert_eq!(
            parent_rows(tab(2), vec![resource_due("SASTRA", "Tuition Fees")]),
            FetchResult::Empty
        );
        // Only SASTRA and Hostel are synced.
        let synced: Vec<FeeInstitution> = FeeDuesTab::all().map(|t| t.0).collect();
        assert_eq!(synced, [FeeInstitution::Sastra, FeeInstitution::Hostel]);
        // The rows map to keys that the student tab would also produce.
        let rows = due_rows(sastra);
        assert_eq!(rows[0].demand_key, "sastra:tuition fees:s2:0");
        assert!(rows.iter().all(|r| r.source.as_deref() == Some("sastra")));
    }
}
