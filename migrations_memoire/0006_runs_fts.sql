-- Les runs dans la recherche (SPEC, « Recherche vectorielle de la mémoire »,
-- étape 4) : tâche, agent et rapport, jamais la transcription. `rowid` est
-- `runs.id`. Le rapport n'est que dans `run.md` : les runs déjà rangés
-- entrent au démarrage (`runs::rattraper_recherche`), et
-- `dashu memoire reindexer` reconstruit tout.
CREATE VIRTUAL TABLE runs_fts USING fts5 (
    tache,
    agent,
    rapport,
    tokenize = 'unicode61 remove_diacritics 2'
);

-- Un run effacé (rétention, reconstruction ou autrement) quitte la
-- recherche et perd ses morceaux.
CREATE TRIGGER runs_efface AFTER DELETE ON runs BEGIN
    DELETE FROM runs_fts WHERE rowid = old.id;
    DELETE FROM morceaux WHERE source = 'run' AND ref = old.id;
END;
