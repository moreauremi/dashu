-- « Donner accès à cette conversation » (SPEC, « Messagerie », 28 décembre 2026).
-- Une ligne : l'auteur du message ouvre cette note ou ce fichier, en lecture, à
-- qui peut lire ce message. Qui l'a donné est l'auteur du message, et la règle
-- est relue à chaque ouverture (src/messagerie/partage.rs).
CREATE TABLE message_acces (
    id         INTEGER PRIMARY KEY,
    message_id INTEGER NOT NULL REFERENCES messages (id) ON DELETE CASCADE,
    note_id    INTEGER REFERENCES notes (id) ON DELETE CASCADE,
    file_id    INTEGER REFERENCES files (id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL,
    CHECK ((note_id IS NULL) != (file_id IS NULL)),
    UNIQUE (message_id, note_id),
    UNIQUE (message_id, file_id)
);
CREATE INDEX message_acces_note ON message_acces (note_id);
CREATE INDEX message_acces_file ON message_acces (file_id);
