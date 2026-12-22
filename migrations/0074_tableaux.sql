-- Tableaux (src/tableaux) : des tableaux blancs dessinés à plusieurs.
--
-- Un tableau appartient à un espace, comme une note : tous ses membres le
-- lisent et le modifient (vue `space_access`, jamais de table de partage). Dans
-- la corbeille, il passe dans l'espace corbeille de son espace (0020).
--
-- `titre` et `contenu` sont chiffrés avec la clé des notes (src/notes/cle.rs,
-- « c1:… ») ; vides, ils restent vides. `contenu` : la liste JSON des objets
-- d'Excalidraw, relus un par un par le serveur (src/tableaux/objets.rs), sans
-- les objets supprimés.
--
-- AUTOINCREMENT : un numéro ne ressert jamais. Un canal en direct encore ouvert
-- sur un tableau effacé ne peut pas tomber sur celui de quelqu'un d'autre.

CREATE TABLE tableaux (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    space_id    INTEGER NOT NULL REFERENCES spaces (id) ON DELETE CASCADE,
    created_by  INTEGER REFERENCES users (id) ON DELETE SET NULL,
    titre       TEXT    NOT NULL DEFAULT '',
    contenu     TEXT    NOT NULL DEFAULT '',
    -- Un de plus à chaque enregistrement du contenu.
    version     INTEGER NOT NULL DEFAULT 0,
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL,
    -- Corbeille : quand, qui, par où. Vides hors de la corbeille.
    deleted_at  INTEGER,
    deleted_by  INTEGER REFERENCES users (id) ON DELETE SET NULL,
    deleted_via TEXT
);
CREATE INDEX tableaux_space ON tableaux (space_id, updated_at);
