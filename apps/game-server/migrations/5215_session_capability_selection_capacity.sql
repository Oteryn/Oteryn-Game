-- Retained session selections follow the server's SELECTED_CAPACITY (384), below the wire limit.
CREATE OR REPLACE FUNCTION game_activity_selection_valid(p_selection BIGINT[]) RETURNS BOOLEAN
LANGUAGE sql IMMUTABLE SET search_path = pg_catalog, public, pg_temp AS $$
    SELECT p_selection IS NOT NULL AND cardinality(p_selection)<=384
       AND (cardinality(p_selection)=0 OR (array_ndims(p_selection)=1 AND array_lower(p_selection,1)=1))
       AND NOT EXISTS(SELECT 1 FROM unnest(p_selection) WITH ORDINALITY v(id,n)
          WHERE id IS NULL OR id NOT BETWEEN 1 AND 4294967295
             OR (n>1 AND p_selection[n-1]>=id));
$$;

ALTER TABLE game_house_transfer_receipts
    DROP CONSTRAINT game_house_transfer_receipts_selection_check,
    ADD CONSTRAINT game_house_transfer_receipts_selection_check
        CHECK (cardinality(selection) BETWEEN 1 AND 384 AND 86=ANY(selection));
