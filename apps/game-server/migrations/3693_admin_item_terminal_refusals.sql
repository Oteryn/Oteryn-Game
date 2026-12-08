-- Restore the item-specific terminal refusals on the shared offline close path.
DO $migration$
DECLARE
    body text := pg_get_functiondef(
        'game_admin_resolve_effect_attempt(text,uuid,text,uuid,text,bigint,text,boolean)'::regprocedure);
    anchor text := $old$(NOT p_local AND p_close_reason NOT IN (
            'ADM_EXPIRED','ADM_FORBIDDEN','ADM_PRECONDITION_FAILED','ADM_CONTROL_MISSING',
            'ADM_PREVIEW_STALE','ADM_INVALID_PARAMS','ADM_TARGET_NOT_FOUND','ADM_RISK_CLASS_MISMATCH'
        ))$old$;
BEGIN
    IF length(body)-length(replace(body,anchor,''))<>length(anchor) THEN
        RAISE EXCEPTION 'ADM item terminal refusal anchor changed';
    END IF;
    EXECUTE replace(body,anchor,$new$(NOT p_local AND p_close_reason NOT IN (
            'ADM_EXPIRED','ADM_FORBIDDEN','ADM_PRECONDITION_FAILED','ADM_CONTROL_MISSING',
            'ADM_PREVIEW_STALE','ADM_INVALID_PARAMS','ADM_TARGET_NOT_FOUND','ADM_RISK_CLASS_MISMATCH'
        ) AND NOT (
            COALESCE(attempt.envelope->>'operation','') IN ('character.item.compensate','character.item.confiscate')
            AND p_close_reason IN (
                'ADM_LIMIT_EXCEEDED','CORRECTION_ALREADY_APPLIED','INVALID_ITEM_DEFINITION',
                'INVENTORY_CAPACITY','ITEM_CUSTODY_MISMATCH','ITEM_HELD_IN_ESCROW',
                'LOSS_ALLOWANCE_EXCEEDED','PROVENANCE_UNVERIFIED','QUANTITY_LIMIT'
            )
        ))$new$);
END $migration$;
