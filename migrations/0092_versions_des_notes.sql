-- Versions d'avant d'une note (SPEC, « Historique d'une note » ;
-- src/notes/historique.rs) : le titre et le texte tels qu'ils étaient juste
-- avant une écriture, chiffrés comme dans `notes`. 30 par note, 30 jours.
CREATE TABLE note_versions (
    id         INTEGER PRIMARY KEY,
    note_id    INTEGER NOT NULL REFERENCES notes (id) ON DELETE CASCADE,
    -- Quand cette version a été remplacée, et par quel compte.
    created_at INTEGER NOT NULL,
    user_id    INTEGER REFERENCES users (id) ON DELETE SET NULL,
    -- NULL : quelqu'un qui écrivait ; « le site » : une version d'avant
    -- remise ; sinon le nom du jeton ou de l'application (« Claude »).
    via        TEXT,
    -- Octets des deux textes rangés. Avant eux : compter ne les lit pas.
    taille     INTEGER NOT NULL,
    title      TEXT    NOT NULL,
    body_md    TEXT    NOT NULL
);

CREATE INDEX note_versions_par_note ON note_versions (note_id, id, created_at, via, taille);

-- Une note qui change d'espace perd ses versions, par quelque chemin que ce
-- soit : ses nouveaux lecteurs ne voient jamais un texte d'avant. Aller dans la
-- corbeille de son espace, ou en revenir, n'est pas changer d'espace.
CREATE TRIGGER note_versions_deplacee AFTER UPDATE OF space_id ON notes
WHEN (SELECT coalesce(trash_of, id) FROM spaces WHERE id = old.space_id)
     IS NOT (SELECT coalesce(trash_of, id) FROM spaces WHERE id = new.space_id)
BEGIN
    DELETE FROM note_versions WHERE note_id = new.id;
END;
