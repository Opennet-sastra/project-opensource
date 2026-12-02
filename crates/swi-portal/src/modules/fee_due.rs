//! Fee dues (roadmap phase 14): `accounts/FeedueIndex.jsp` and `accounts/Feedue.jsp?arg=N`.
//!
//! # Structure (from live captures)
//!
//! * **Index** (`FeedueIndex.jsp`): no data, one clickable `<div>` per institution whose
//!   `onclick` is `funLoadFeeDue(N)`; the script loads `../accounts/Feedue.jsp?arg=N` into the
//!   page. Seen tabs: `1` "SASTRA Due", `2` "Hostel Due", `4` "SRC Due", `7` "Chennai Campus Due".
//!   [`FeeDueIndex`] parses the tabs so a new institution is picked up without a code change.
//! * **Due page** (`Feedue.jsp?arg=N`): a `<form id="frmFeeDue">` holding one table titled
//!   "FEE DUE" with columns *(checkbox)*, `Sem.`, `Fee Details`, `Due Date`, `Due Amount`. Each
//!   data row's checkbox value is `amount,dueId,allowed` (the page's own script reads `arr[0]`
//!   as the amount, `arr[1]` as the transaction id and `arr[2] == 1` as "may be selected").
//!   After the rows: a `Total :` row, a payment-gateway row and an "Exam Fee Split-up" notes
//!   row; all are skipped.
//! * **Empty state**: the same form with a lone `No Record(s) Found` row and **no** `<table>`
//!   start tag. That is [`FetchResult::Empty`], not an error.
//!
//! # Read-only
//!
//! The form posts to payment gateways (`online/CUBRequest.jsp`, `online/ZOHORequest.jsp`, ...)
//! and a cancel handler (`accounts/FeedueInner.jsp`). This module only reads the page; those
//! endpoints are on the transport denylist ([`crate::http::FORBIDDEN_PATH_FRAGMENTS`]).

use crate::{
    engine,
    modules::{Page, PageId},
    parse, PortalClient,
};
use chrono::NaiveDate;
use serde::Serialize;
use swi_core::{FetchResult, Raw, Result, Session};

/// Column headers that identify the due table.
const HEADERS: [&str; 4] = ["Sem.", "Fee Details", "Due Date", "Due Amount"];
use super::empty_state::NO_RECORDS;

/// The institution a due page belongs to (the `arg` of `Feedue.jsp`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum FeeInstitution {
    /// "SASTRA Due" (`arg=1`): university fees (tuition, exam, ...).
    Sastra,
    /// "Hostel Due" (`arg=2`).
    Hostel,
    /// "SRC Due" (`arg=4`).
    Src,
    /// "Chennai Campus Due" (`arg=7`).
    ChennaiCampus,
}

impl FeeInstitution {
    /// Every known institution, in index order.
    pub const ALL: &'static [FeeInstitution] =
        &[Self::Sastra, Self::Hostel, Self::Src, Self::ChennaiCampus];

    /// The `arg` value of `Feedue.jsp`.
    pub const fn arg(self) -> u32 {
        match self {
            Self::Sastra => 1,
            Self::Hostel => 2,
            Self::Src => 4,
            Self::ChennaiCampus => 7,
        }
    }

    /// Institution for an `arg` value.
    pub fn from_arg(arg: u32) -> Option<Self> {
        Self::ALL.iter().copied().find(|i| i.arg() == arg)
    }

    /// Registry page of this institution's due page.
    pub const fn page(self) -> PageId {
        match self {
            Self::Sastra => PageId::FeeDueCampus,
            Self::Hostel => PageId::FeeDueHostel,
            Self::Src => PageId::FeeDueSrc,
            Self::ChennaiCampus => PageId::FeeDueChennai,
        }
    }

    /// Stable `snake_case` name (`sastra`, `hostel`, `src`, `chennai_campus`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sastra => "sastra",
            Self::Hostel => "hostel",
            Self::Src => "src",
            Self::ChennaiCampus => "chennai_campus",
        }
    }
}

/// One institution tab of the index page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FeeDueTab {
    /// `arg` passed to `Feedue.jsp`.
    pub arg: u32,
    /// Label as shown (`SASTRA Due`, ...).
    pub label: String,
    /// The known institution for `arg`, if any.
    pub institution: Option<FeeInstitution>,
}

impl FeeDueTab {
    /// Path of this tab's due page.
    pub fn path(&self) -> String {
        due_path(self.arg)
    }
}

/// Path of the due page for `arg`.
pub fn due_path(arg: u32) -> String {
    format!("accounts/Feedue.jsp?arg={arg}")
}

/// One fee demand row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FeeDue {
    /// `Sem.` column (the semester the demand belongs to).
    pub semester: Option<u32>,
    /// `Fee Details` column: the fee title as shown (`Tuition Fees`, ...).
    pub fee_details: String,
    /// `Due Date` column.
    pub due_date: Option<Raw<NaiveDate>>,
    /// `Due Amount` column in paise.
    pub amount_paise: Raw<i64>,
    /// The portal's id for this demand (second field of the row checkbox value). Stable across
    /// amount and date revisions, so it is the demand key when present.
    pub due_id: Option<String>,
    /// Third field of the checkbox value (`1` = may be selected for payment). `None` when the
    /// row has no checkbox.
    pub payable: Option<bool>,
}

/// The index page: which institution tabs exist.
pub struct FeeDueIndex;

impl Page for FeeDueIndex {
    const ID: PageId = PageId::FeeDueIndex;
    type Output = Vec<FeeDueTab>;

    fn parse(html: &str) -> FetchResult<Self::Output> {
        engine::from_result((|| {
            let name = Self::ID.name();
            engine::require_markers(name, html, &["funLoadFeeDue", "Feedue.jsp"])?;
            let doc = parse::document(html);
            let mut tabs: Vec<FeeDueTab> = Vec::new();
            for el in parse::select_all(&doc, "[onclick]") {
                let Some(arg) = el.value().attr("onclick").and_then(load_arg) else {
                    continue;
                };
                if tabs.iter().any(|t| t.arg == arg) {
                    continue;
                }
                tabs.push(FeeDueTab {
                    arg,
                    label: parse::element_text(el),
                    institution: FeeInstitution::from_arg(arg),
                });
            }
            Ok(engine::rows_or_empty(tabs))
        })())
    }
}

/// `N` from `funLoadFeeDue(N)`.
fn load_arg(onclick: &str) -> Option<u32> {
    let rest = onclick.split_once("funLoadFeeDue(")?.1;
    let inner = rest.split_once(')')?.0;
    inner.trim().trim_matches(['\'', '"']).parse().ok()
}

/// Parse any `Feedue.jsp?arg=N` page; `page` names it in errors.
pub fn parse_due(page: &str, html: &str) -> FetchResult<Vec<FeeDue>> {
    engine::from_result((|| {
        engine::require_markers(page, html, &["frmFeeDue"])?;
        let doc = parse::document(html);
        let Some(table) = parse::find_table_with_headers(&doc, &HEADERS) else {
            // No `<table>` in the empty state, so look at the page text (comments excluded).
            let text = parse::element_text(doc.root_element()).to_lowercase();
            return if text.contains(&NO_RECORDS.to_lowercase()) {
                Ok(FetchResult::Empty)
            } else {
                Err(engine::layout_changed(page, "fee due table not found"))
            };
        };
        let rows: Vec<_> = table
            .select(&parse::selector("tr"))
            .map(|tr| {
                let cells: Vec<String> = tr
                    .children()
                    .filter_map(parse::Element::wrap)
                    .filter(|c| matches!(c.value().name(), "td" | "th"))
                    .map(parse::element_text)
                    .collect();
                (tr, cells)
            })
            .collect();
        let header_at = rows
            .iter()
            .position(|(_, c)| HEADERS.iter().all(|h| parse::column_index(c, h).is_some()))
            .ok_or_else(|| engine::layout_changed(page, "fee due header row"))?;
        let header = &rows[header_at].1;
        let col = |h: &str| parse::column_index(header, h).expect("header checked above");
        let (sem, details, date, amount) = (
            col(HEADERS[0]),
            col(HEADERS[1]),
            col(HEADERS[2]),
            col(HEADERS[3]),
        );
        let mut out = Vec::new();
        for (tr, cells) in &rows[header_at + 1..] {
            // Total, gateway and notes rows have fewer cells.
            if cells.len() != header.len() || cells.iter().all(String::is_empty) {
                continue;
            }
            let amount_text = &cells[amount];
            let paise = parse::parse_money_paise(amount_text)
                .ok_or_else(|| engine::parse_error(page, "Due Amount is not an amount"))?;
            let due_date = match parse::non_blank(&cells[date]) {
                None => None,
                Some(t) => Some(
                    parse::raw_date(&t)
                        .ok_or_else(|| engine::parse_error(page, "Due Date is not a date"))?,
                ),
            };
            let checkbox = parse::select_in(*tr, "input[type=checkbox]")
                .and_then(|c| c.value().attr("value"))
                .map(|v| v.split(',').map(str::trim).collect::<Vec<_>>());
            let due_id = checkbox
                .as_ref()
                .and_then(|p| p.get(1))
                .filter(|id| !id.is_empty())
                .map(|id| (*id).to_owned());
            let payable = checkbox
                .as_ref()
                .and_then(|p| p.get(2))
                .map(|flag| *flag == "1");
            out.push(FeeDue {
                semester: parse::parse_int(&cells[sem]).and_then(|n| u32::try_from(n).ok()),
                fee_details: cells[details].clone(),
                due_date,
                amount_paise: Raw::new(amount_text.clone(), paise),
                due_id,
                payable,
            });
        }
        Ok(engine::rows_or_empty(out))
    })())
}

macro_rules! due_page {
    ($(#[$doc:meta])* $name:ident => $id:ident) => {
        $(#[$doc])*
        pub struct $name;

        impl Page for $name {
            const ID: PageId = PageId::$id;
            type Output = Vec<FeeDue>;

            fn parse(html: &str) -> FetchResult<Self::Output> {
                parse_due(Self::ID.name(), html)
            }
        }
    };
}

due_page!(
    /// "SASTRA Due" (`arg=1`).
    FeeDueSastra => FeeDueCampus
);
due_page!(
    /// "Hostel Due" (`arg=2`).
    FeeDueHostel => FeeDueHostel
);
due_page!(
    /// "SRC Due" (`arg=4`).
    FeeDueSrc => FeeDueSrc
);
due_page!(
    /// "Chennai Campus Due" (`arg=7`).
    FeeDueChennai => FeeDueChennai
);

/// Pure parser for any due page (offline / tests).
pub fn parse(html: &str) -> FetchResult<Vec<FeeDue>> {
    parse_due("fee_due", html)
}

/// Fetch and parse the index page.
pub async fn fetch_index(
    client: &PortalClient,
    session: &Session,
) -> Result<FetchResult<Vec<FeeDueTab>>> {
    client.fetch::<FeeDueIndex>(session).await
}

/// Fetch and parse the due page of one known institution (`Feedue.jsp?arg=N`), without the
/// index.
pub async fn fetch_institution(
    client: &PortalClient,
    session: &Session,
    institution: FeeInstitution,
) -> Result<FetchResult<Vec<FeeDue>>> {
    let name = institution.page().name();
    client
        .fetch_path(session, name, &due_path(institution.arg()), |html| {
            parse_due(name, html)
        })
        .await
}

/// Fetch and parse the due page of one index tab.
pub async fn fetch(
    client: &PortalClient,
    session: &Session,
    tab: &FeeDueTab,
) -> Result<FetchResult<Vec<FeeDue>>> {
    let name = tab
        .institution
        .map_or("fee_due", |i| i.page().name())
        .to_owned();
    client
        .fetch_path(session, &name, &tab.path(), |html| parse_due(&name, html))
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::is_forbidden_path;
    use swi_core::Error;

    const INDEX: &str = r#"<html><head><script>
        function funLoadFeeDue(a){ urlNew="../accounts/Feedue.jsp?arg="+a; }
        </script></head><body><div class="row">
        <div class="column" onclick="funLoadFeeDue(1)">SASTRA Due</div>
        <div class="column" onclick="funLoadFeeDue(2)">Hostel Due</div>
        <div class="column" onclick="funLoadFeeDue(4)">SRC Due</div>
        <div class="column" onclick="funLoadFeeDue(9)">New Campus Due</div>
        </div></body></html>"#;

    fn due_row(id: &str, sem: &str, title: &str, date: &str, amount: &str) -> String {
        format!(
            r#"<TR><TD><input type=checkbox id='chkFeeDue1' value='100,{id},1' onclick='funCheckDue(1,1,1)'></TD>
            <TD class="tablecontent01"> {sem}</TD><TD class="tablecontent01"> {title} </TD>
            <TD class="tablecontent01">{date}</TD><TD class="tablecontent01" align="right"> {amount}</TD>
            <input type="hidden" id="hdnGROUP1" value="1"></TR>"#
        )
    }

    fn due_page(rows: &str) -> String {
        format!(
            r#"<script>function funPayOnline(a){{ urlNew="../online/CUBRequest.jsp"; }}</script>
            <form id="frmFeeDue" name="frmFeeDue" method=post>
            <table border="1"><TR class="ui-widget-header"><TD colspan='5'>FEE DUE</TD></TR>
            <TR class="ui-widget-header"><TD>&nbsp;</TD><TD>Sem.</TD><TD>Fee Details</TD>
            <TD NOWRAP>Due Date</TD><TD>Due Amount</TD></TR>
            {rows}
            <TR><TD colspan="4" align="right"><B>Total :</B></TD><TD><B> 1,234.50</B></TD></TR>
            <TD class="ui-state-highlight" colspan="5"><input type="button" id="btnPayOnline" value="Pay Online"></TD></TR>
            <tr><td colspan="5"><p>Exam Fee Split-up :</p></td></tr>
            </TABLE><input type="hidden" id="hdnStudentId" value="1"></form>"#
        )
    }

    const EMPTY: &str = r#"<script>function f(){}</script>
        <form id="frmFeeDue" name="frmFeeDue" method=post autocomplete='off'>
        <TR class="ui-widget-header"><TD align=center colspan='5'>No Record(s) Found</TD></TR>
        </TABLE><input type="hidden" id="hdnStudentId" value="1"></form>"#;

    #[test]
    fn index_lists_tabs() {
        let FetchResult::Fresh(tabs) = FeeDueIndex::parse(INDEX) else {
            panic!("expected tabs");
        };
        assert_eq!(tabs.len(), 4);
        assert_eq!(tabs[0].label, "SASTRA Due");
        assert_eq!(tabs[0].institution, Some(FeeInstitution::Sastra));
        assert_eq!(tabs[2].institution, Some(FeeInstitution::Src));
        assert_eq!(tabs[3].arg, 9);
        assert_eq!(tabs[3].institution, None);
        assert_eq!(tabs[1].path(), "accounts/Feedue.jsp?arg=2");
        for t in &tabs {
            assert!(!is_forbidden_path(&t.path()));
        }
    }

    #[test]
    fn index_without_markers_is_layout_changed() {
        assert!(matches!(
            FeeDueIndex::parse("<div>Fees</div>"),
            FetchResult::Failed {
                error: Error::LayoutChanged { .. },
                ..
            }
        ));
    }

    #[test]
    fn parses_due_rows() {
        let html = due_page(&format!(
            "{}{}",
            due_row("5001", "3", "Tuition Fees", "15-12-2026", "1,000.50"),
            due_row("5002", "3", "Examination Fees", "", "234")
        ));
        let FetchResult::Fresh(rows) = FeeDueSastra::parse(&html) else {
            panic!("expected rows");
        };
        assert_eq!(rows.len(), 2);
        let r = &rows[0];
        assert_eq!(r.semester, Some(3));
        assert_eq!(r.fee_details, "Tuition Fees");
        assert_eq!(r.amount_paise.value, 100_050);
        assert_eq!(r.amount_paise.raw, "1,000.50");
        assert_eq!(
            r.due_date.as_ref().map(|d| d.value),
            NaiveDate::from_ymd_opt(2026, 12, 15)
        );
        assert_eq!(r.due_id.as_deref(), Some("5001"));
        assert_eq!(r.payable, Some(true));
        assert_eq!(rows[1].due_date, None);
        assert_eq!(rows[1].amount_paise.value, 23_400);
    }

    #[test]
    fn no_records_is_empty() {
        assert_eq!(FeeDueHostel::parse(EMPTY), FetchResult::Empty);
        assert_eq!(parse(&due_page("")), FetchResult::Empty);
    }

    #[test]
    fn missing_form_is_layout_changed() {
        let err = |html: &str| match parse(html) {
            FetchResult::Failed { error, .. } => error,
            other => panic!("expected failure, got {other:?}"),
        };
        assert!(matches!(
            err("<table><tr><td>Sem.</td></tr></table>"),
            Error::LayoutChanged { .. }
        ));
        // Form present but neither the table nor the empty-state text.
        assert!(matches!(
            err(r#"<form id="frmFeeDue"><p>Maintenance</p></form>"#),
            Error::LayoutChanged { .. }
        ));
    }

    #[test]
    fn bad_amount_is_parse_error() {
        let html = due_page(&due_row("1", "1", "Tuition Fees", "01-01-2026", "abc"));
        assert!(matches!(
            parse(&html),
            FetchResult::Failed {
                error: Error::Parse { .. },
                ..
            }
        ));
    }

    #[test]
    fn institutions_map_to_registry() {
        for i in FeeInstitution::ALL {
            assert_eq!(FeeInstitution::from_arg(i.arg()), Some(*i));
            assert_eq!(i.page().path(), due_path(i.arg()));
        }
    }
}
