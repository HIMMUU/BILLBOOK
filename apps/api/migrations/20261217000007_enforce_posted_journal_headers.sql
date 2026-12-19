CREATE OR REPLACE FUNCTION ensure_posted_journal_header_balanced()
RETURNS TRIGGER
LANGUAGE plpgsql
AS $$
DECLARE
    debit_total NUMERIC;
    credit_total NUMERIC;
BEGIN
    IF NEW.status = 'posted' THEN
        SELECT COALESCE(SUM(debit_minor), 0), COALESCE(SUM(credit_minor), 0)
        INTO debit_total, credit_total
        FROM journal_lines
        WHERE journal_entry_id = NEW.id;

        IF debit_total = 0 OR debit_total <> credit_total THEN
            RAISE EXCEPTION 'Journal entry % is unbalanced', NEW.id
                USING ERRCODE = '23514';
        END IF;
    END IF;

    RETURN NULL;
END;
$$;

CREATE CONSTRAINT TRIGGER posted_journal_headers_must_balance
AFTER INSERT OR UPDATE ON journal_entries
DEFERRABLE INITIALLY DEFERRED
FOR EACH ROW
EXECUTE FUNCTION ensure_posted_journal_header_balanced();
