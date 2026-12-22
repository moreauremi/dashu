-- La messagerie s'ouvre aux comptes personnels qui partagent un espace (SPEC,
-- « Messagerie »). `conversations.organisation_id` devient facultatif : NULL,
-- la conversation est entre comptes personnels. SQLite ne retire pas un NOT
-- NULL : la table est reconstruite, lignes et numéros gardés.
--
-- Un compte d'école et un compte personnel ne sont jamais dans la même
-- conversation : `conversation_membres_meme_org` compare avec IS NOT, où NULL
-- n'est égal qu'à NULL.

-- Les déclencheurs des autres tables qui nomment `conversations` empêchent de
-- renommer la neuve : retirés ici, reposés à l'identique plus bas.
DROP TRIGGER conversation_membres_meme_org;
DROP TRIGGER conversation_membres_depart;
DROP TRIGGER messages_blocage;

CREATE TABLE conversations_neuve (
    -- AUTOINCREMENT : un numéro ne ressert jamais (0070).
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    -- L'école des membres ; NULL : comptes personnels.
    organisation_id INTEGER REFERENCES organisations (id) ON DELETE CASCADE,
    genre           TEXT    NOT NULL CHECK (genre IN ('directe', 'groupe')),
    titre           TEXT    NOT NULL DEFAULT '',
    -- « petit:grand » : une seule conversation par paire. Vidée au départ de
    -- l'un des deux (le numéro d'un compte supprimé peut resservir).
    paire           TEXT    UNIQUE,
    cree_par        INTEGER REFERENCES users (id) ON DELETE SET NULL,
    created_at      INTEGER NOT NULL,
    -- Dernier message ou dernière arrivée : l'ordre de la liste.
    dernier_at      INTEGER NOT NULL
);
INSERT INTO conversations_neuve (id, organisation_id, genre, titre, paire, cree_par, created_at, dernier_at)
    SELECT id, organisation_id, genre, titre, paire, cree_par, created_at, dernier_at FROM conversations;
-- Le compteur aussi : la dernière conversation a pu être effacée.
DELETE FROM sqlite_sequence WHERE name = 'conversations_neuve';
INSERT INTO sqlite_sequence (name, seq)
    SELECT 'conversations_neuve', seq FROM sqlite_sequence WHERE name = 'conversations';

DROP TABLE conversations;
ALTER TABLE conversations_neuve RENAME TO conversations;
CREATE INDEX conversations_cree_par ON conversations (cree_par, created_at);
CREATE INDEX conversations_organisation ON conversations (organisation_id);

CREATE TRIGGER conversations_org_fixe BEFORE UPDATE OF organisation_id ON conversations
BEGIN SELECT RAISE(ABORT, 'organisation différente'); END;
CREATE TRIGGER conversation_membres_meme_org BEFORE INSERT ON conversation_membres
BEGIN SELECT RAISE(ABORT, 'organisation différente')
 WHERE (SELECT organisation_id FROM users WHERE id = NEW.user_id)
       IS NOT (SELECT organisation_id FROM conversations WHERE id = NEW.conversation_id);
END;
CREATE TRIGGER messages_blocage BEFORE INSERT ON messages
BEGIN SELECT RAISE(ABORT, 'comptes bloqués')
 WHERE EXISTS (SELECT 1 FROM conversations c
                 JOIN conversation_membres m ON m.conversation_id = c.id
                 JOIN blocages_mutuels b ON b.user_id = NEW.auteur_id AND b.autre_id = m.user_id
               WHERE c.id = NEW.conversation_id AND c.genre = 'directe');
END;
CREATE TRIGGER conversation_membres_depart AFTER DELETE ON conversation_membres
BEGIN
    UPDATE conversations SET paire = NULL WHERE id = OLD.conversation_id;
    DELETE FROM conversations WHERE id = OLD.conversation_id
       AND NOT EXISTS (SELECT 1 FROM conversation_membres
                        WHERE conversation_id = OLD.conversation_id AND etat = 'actif');
END;

-- Une école ouvre sa messagerie elle-même (console), comme son annuaire :
-- MESSAGERIE_ACTIVE ne suffit pas pour ses comptes.
ALTER TABLE organisations ADD COLUMN messagerie_ouverte INTEGER NOT NULL DEFAULT 0;

-- L'accord de chacun : date et version des conditions lues, gardées après un
-- retrait (la preuve) ; `messages_retrait_le` décide, et un nouvel accord le
-- vide. À partir de MESSAGERIE_POUR_TOUS_LE, on est joignable sans avoir
-- répondu, sauf retrait. Part avec le compte.
ALTER TABLE users ADD COLUMN messages_accord_le INTEGER;
ALTER TABLE users ADD COLUMN messages_accord_version TEXT;
ALTER TABLE users ADD COLUMN messages_retrait_le INTEGER;
