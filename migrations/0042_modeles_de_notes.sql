-- Modèles de notes, par compte (SPEC, « Modèles de notes ») : un nom et du
-- Markdown, où `#cours` et `#date` sont remplacés à la création de la note.
-- Les trois modèles d'origine (Cours, Réunion, Fiche E5) ne sont pas ici :
-- ils sont dans le code, et un modèle du compte de même nom (majuscules
-- ignorées par le code, pas par la base) les remplace.
CREATE TABLE note_templates (
    id         INTEGER PRIMARY KEY,
    user_id    INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name       TEXT    NOT NULL,
    body_md    TEXT    NOT NULL,
    created_at INTEGER NOT NULL,
    UNIQUE (user_id, name)
);
