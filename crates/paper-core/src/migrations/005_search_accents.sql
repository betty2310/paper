-- Migration 5: search finds every Vietnamese letter by the plain one. The
-- tokenizer's default left "ậ" and other letters with two accents alone.
-- plain_d is the Library's own function, for "đ".
CREATE VIRTUAL TABLE items_fts_new USING fts5(
  item_id UNINDEXED, title, authors, container_title, abstract, tags, note, annotation_text,
  tokenize = 'unicode61 remove_diacritics 2'
);
INSERT INTO items_fts_new
  SELECT item_id, plain_d(title), plain_d(authors), plain_d(container_title), plain_d(abstract),
         plain_d(tags), plain_d(note), plain_d(annotation_text)
  FROM items_fts;
DROP TABLE items_fts;
ALTER TABLE items_fts_new RENAME TO items_fts;
