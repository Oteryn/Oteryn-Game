-- An item use may leave two items: what the used item becomes and what it gives beside it.
ALTER TABLE game_item_consume_transform_records
 DROP CONSTRAINT game_item_consume_transform_records_outputs_check;
ALTER TABLE game_item_consume_transform_records
 ADD CONSTRAINT game_item_consume_transform_records_outputs_check CHECK(
  jsonb_typeof(outputs)='array' AND jsonb_array_length(outputs) BETWEEN 0 AND
   CASE WHEN recipe LIKE 'oteryn:event-container.%' THEN 62
        WHEN recipe LIKE 'oteryn:novelty-item.%' THEN 2
        ELSE 1 END);
