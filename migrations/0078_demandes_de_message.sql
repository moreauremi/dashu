-- Demander à écrire à un compte personnel par son @nom exact
-- (src/messagerie/demandes.rs). Une ligne existe même si personne ne recevra la
-- demande (`pour_id` vide) : l'expéditeur voit la même chose dans tous les cas.
-- Effacée 60 jours après l'envoi.
CREATE TABLE message_demandes (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    de_id      INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- Le @nom tapé, sans l'arobase, qu'il existe ou non.
    nom        TEXT    NOT NULL,
    -- NULL : personne, ou un compte supprimé depuis. Jamais CASCADE : la ligne
    -- qui disparaît dirait à l'expéditeur que le compte existait.
    pour_id    INTEGER REFERENCES users (id) ON DELETE SET NULL,
    created_at INTEGER NOT NULL,
    reponse    TEXT    CHECK (reponse IN ('acceptee', 'refusee')),
    repondu_le INTEGER,
    -- La seule unicité : elle ne dépend que de l'expéditeur.
    UNIQUE (de_id, nom)
);
CREATE INDEX message_demandes_pour ON message_demandes (pour_id, created_at);
CREATE INDEX message_demandes_age ON message_demandes (created_at);

-- « Recevoir des demandes par @nom » : NULL tant que la question n'a pas de
-- réponse, et c'est non. Avec la date de la réponse.
ALTER TABLE users ADD COLUMN messages_demandes INTEGER;
ALTER TABLE users ADD COLUMN messages_demandes_le INTEGER;
