-- Un envoi terminé laisse 24 heures le numéro du fichier créé : si la dernière
-- réponse s'est perdue, redemander la fin rend ce fichier au lieu d'un échec,
-- et l'app ne renvoie pas tout. Effacé par le ménage des envois
-- (`files::cleanup_stale`).
CREATE TABLE uploads_finis (
    id      TEXT    PRIMARY KEY,   -- celui de `uploads`
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    file_id INTEGER REFERENCES files (id) ON DELETE SET NULL,  -- NULL : fichier effacé
    fini_le INTEGER NOT NULL
) WITHOUT ROWID;
CREATE INDEX uploads_finis_compte ON uploads_finis (user_id);
CREATE INDEX uploads_finis_fichier ON uploads_finis (file_id);
CREATE INDEX uploads_finis_age ON uploads_finis (fini_le);
