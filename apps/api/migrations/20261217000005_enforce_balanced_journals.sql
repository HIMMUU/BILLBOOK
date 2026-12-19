CREATE OR REPLACE FUNCTION ensure_journal_entry_balanced()
RETURNS TRIGGER
LANGUAGE plpgsql
AS $$
DECLARE
    entry_id UUID;
    entry_status VARCHAR(16);
    debit_total NUMERIC;
    credit_total NUMERIC;
BEGIN
    entry_id := COALESCE(NEW.journal_entry_id, OLD.journal_entry_id);
    SELECT status INTO entry_status
    FROM journal_entries
    WHERE id = entry_id;

    IF entry_status = 'posted' THEN
        SELECT COALESCE(SUM(debit_minor), 0), COALESCE(SUM(credit_minor), 0)
        INTO debit_total, credit_total
        FROM journal_lines
        WHERE journal_entry_id = entry_id;

        IF debit_total = 0 OR debit_total <> credit_total THEN
            RAISE EXCEPTION 'Journal entry % is unbalanced', entry_id
                USING ERRCODE = '23514';
        END IF;
    END IF;

    RETURN NULL;
END;
$$;

CREATE CONSTRAINT TRIGGER journal_entries_must_balance
AFTER INSERT OR UPDATE OR DELETE ON journal_lines
DEFERRABLE INITIALLY DEFERRED
FOR EACH ROW
EXECUTE FUNCTION ensure_journal_entry_balanced();

