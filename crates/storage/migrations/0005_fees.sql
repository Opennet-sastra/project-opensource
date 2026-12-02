-- 0005: fee fields seen on the real portal pages (additive only).
--
-- * fee_dues.semester           `Sem.` column of accounts/Feedue.jsp (the demand's semester).
-- * payment_receipts.source     institution the fee was collected for, normalised
--                               (`sastra`, `hostel`, ...) from the `Institution` column.
-- * payment_receipts.category   tuition / hostel / mess / exam / other, assigned by the facade.
-- * payment_receipts.semester   `Sem.` column of the fee collections page (resource 12).
--
-- All columns are nullable, so existing rows stay valid.

ALTER TABLE fee_dues ADD COLUMN semester INTEGER CHECK (semester >= 0);
ALTER TABLE payment_receipts ADD COLUMN source TEXT;
ALTER TABLE payment_receipts ADD COLUMN category TEXT;
ALTER TABLE payment_receipts ADD COLUMN semester INTEGER CHECK (semester >= 0);
