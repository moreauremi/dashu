-- Clé d'envoi facultative de `POST /tasks` : le même envoi, rejoué après une
-- coupure, ne crée pas deux tâches (`api::task_create`). Une table, et non une
-- colonne de `tasks` : supprimer une tâche efface sa ligne, et la clé doit
-- rester pour que l'envoi en retard ne la recrée pas. Part avec le compte.
CREATE TABLE task_envois (
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    cle     TEXT    NOT NULL,
    task_id INTEGER REFERENCES tasks (id) ON DELETE SET NULL,  -- NULL : tâche supprimée
    PRIMARY KEY (user_id, cle)
) WITHOUT ROWID;
CREATE INDEX task_envois_tache ON task_envois (task_id);
