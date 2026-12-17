-- Notes chiffrées au repos (SPEC, « Notes chiffrées au repos »).
--
-- Le titre et le texte des notes sont désormais rangés chiffrés par dashu
-- (`src/notes/cle.rs`). `encrypted` dit si une ligne l'est déjà : les notes
-- d'avant cette migration (0) sont chiffrées par lots au démarrage suivant ;
-- toute note créée ensuite l'est dès son écriture (1 par défaut : une note en
-- clair insérée par erreur serait refusée à la lecture, pas affichée).
ALTER TABLE notes ADD COLUMN encrypted INTEGER NOT NULL DEFAULT 1;
UPDATE notes SET encrypted = 0;

-- L'index de recherche ne peut plus lire le texte dans `notes` : il devient
-- un index sans contenu (`content=''`), que dashu remplit avec le clair à
-- chaque écriture. `detail = column` : il garde les mots de chaque note et
-- leur colonne, pas leurs positions ; on ne peut donc pas y relire le texte
-- dans l'ordre (les recherches par phrase ne marchent plus : dashu n'en fait
-- pas, chaque mot est cherché seul, `notes::fts_query`).
-- `contentless_delete` : une note supprimée (même en cascade) en sort par un
-- simple DELETE, sans redonner ses mots. Le démarrage le remplit de nouveau.
DROP TRIGGER notes_fts_insert;
DROP TRIGGER notes_fts_delete;
DROP TRIGGER notes_fts_update;
DROP TABLE notes_fts;
CREATE VIRTUAL TABLE notes_fts USING fts5 (
    title,
    body_md,
    content = '',
    contentless_delete = 1,
    detail = column,
    tokenize = 'unicode61 remove_diacritics 2'
);
CREATE TRIGGER notes_fts_delete AFTER DELETE ON notes BEGIN
    DELETE FROM notes_fts WHERE rowid = old.id;
END;
