-- Clé d'envoi facultative de `POST /notes`, comme celle des tâches (0075) : le
-- même envoi rejoué rend la même note. À part de `task_envois` : la même clé
-- peut servir à une tâche et à une note. Part avec le compte.
CREATE TABLE note_envois (
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    cle     TEXT    NOT NULL,
    note_id INTEGER REFERENCES notes (id) ON DELETE SET NULL,  -- NULL : note effacée
    PRIMARY KEY (user_id, cle)
) WITHOUT ROWID;
CREATE INDEX note_envois_note ON note_envois (note_id);
