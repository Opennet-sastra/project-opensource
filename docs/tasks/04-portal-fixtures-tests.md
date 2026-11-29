# 04 · Portal parser fixtures and tests

**Owner:** _unassigned_ · **Area:** `crates/scraper/src/portal/student.rs`, `fixtures/`

## Problem

The public-site parsers have offline fixture tests (`scraper/src/public/tests.rs`).
The authenticated portal parsers have **none**. When SASTRA changes a page,
nothing tells us until users report it.

Portal pages without tests (all under `StudentDetailsResources.jsp`):

| Scraper | `resourceid` |
|---|---|
| `scrape_profile` | profile page |
| `scrape_attendance` | 7 |
| `scrape_marks` | 22 |
| `scrape_grades` (GPA + grades) | 28 |
| `scrape_exam_schedule` | 23 |
| `scrape_hostel` | 3 |
| `scrape_absent_hours` | 25 |
| `scrape_course_history` | 4 |

## Steps

1. Split each `scrape_*` into fetch and `parse_*(html: &str) -> Result<T, DomainError>`,
   the same way `extract_faculty_from_document` was split out.
2. Save one HTML page per resource into `fixtures/portal/`.
   **Sanitise it first:** replace the name, register number, DOB, phone,
   email, address, photo and any session IDs with fake values. Review the
   diff before committing.
3. Add `scraper/src/portal/tests.rs` (declared with `#[cfg(test)] mod tests;`)
   covering normal data, empty tables and malformed rows.

Also see `docs/portal-scraper-checklist.md` for the endpoint inventory and the
rule that mutation endpoints must never be called during sync.

## Done when

- [ ] Every scraper above has a `parse_*` function with at least one fixture test
- [ ] No real personal data in `fixtures/` (the reviewer checks this)
- [ ] Checklist doc updated: "parser tests/fixture not located" → done
