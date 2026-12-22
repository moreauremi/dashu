-- Messagerie de Survol (SPEC, « Messagerie », 22 décembre 2026). Éteinte tant
-- que MESSAGERIE_ACTIVE n'est pas 1.
--
-- Textes en clair (décision de Rémi, 20 décembre 2026), gardés 12 mois.
-- L'isolement entre écoles et le blocage sont tenus par la base.

CREATE TABLE conversations (
    -- AUTOINCREMENT, ici et pour les messages : un numéro ne ressert jamais,
    -- « lu jusqu'à » et « arrivé à partir de » restent vrais après une purge.
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    organisation_id INTEGER NOT NULL REFERENCES organisations (id) ON DELETE CASCADE,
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
CREATE INDEX conversations_cree_par ON conversations (cree_par, created_at);
CREATE INDEX conversations_organisation ON conversations (organisation_id);

-- Le responsable d'un groupe n'est écrit nulle part : c'est le plus ancien
-- membre actif (`id` le plus petit), quel que soit le départ des autres.
CREATE TABLE conversation_membres (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    conversation_id INTEGER NOT NULL REFERENCES conversations (id) ON DELETE CASCADE,
    user_id         INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- « refus » : a décliné, ne peut plus être invité dans ce groupe.
    etat            TEXT    NOT NULL DEFAULT 'actif' CHECK (etat IN ('actif', 'invite', 'refus')),
    invite_par      INTEGER REFERENCES users (id) ON DELETE SET NULL,
    -- Rien de ce qui précède son arrivée n'est lisible.
    depuis_id       INTEGER NOT NULL DEFAULT 0,
    lu_id           INTEGER NOT NULL DEFAULT 0,
    silencieux      INTEGER NOT NULL DEFAULT 0,
    created_at      INTEGER NOT NULL,
    UNIQUE (conversation_id, user_id)
);
CREATE INDEX conversation_membres_user ON conversation_membres (user_id, etat);
CREATE INDEX conversation_membres_invite_par ON conversation_membres (invite_par, created_at);

CREATE TABLE messages (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    conversation_id INTEGER NOT NULL REFERENCES conversations (id) ON DELETE CASCADE,
    -- NULL : « Compte supprimé ».
    auteur_id       INTEGER REFERENCES users (id) ON DELETE SET NULL,
    corps           TEXT    NOT NULL CHECK (length(corps) <= 2000),
    -- Ligne d'événement (« a rejoint le groupe ») : un code, jamais du texte.
    evenement       TEXT    CHECK (evenement IN ('cree', 'rejoint', 'parti', 'retire', 'renomme')),
    -- Tirée au hasard par l'appareil : un envoi rejoué après une coupure ne
    -- crée pas de doublon.
    cle             TEXT,
    reponse_a       INTEGER REFERENCES messages (id) ON DELETE SET NULL,
    created_at      INTEGER NOT NULL,
    modifie_at      INTEGER,
    supprime_at     INTEGER,
    UNIQUE (auteur_id, cle)
);
CREATE INDEX messages_conversation ON messages (conversation_id, id);
CREATE INDEX messages_auteur ON messages (auteur_id, created_at);
CREATE INDEX messages_reponse ON messages (reponse_a);
CREATE INDEX messages_age ON messages (created_at);

-- Une réaction par personne et par message.
CREATE TABLE message_reactions (
    message_id INTEGER NOT NULL REFERENCES messages (id) ON DELETE CASCADE,
    user_id    INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    emoji      TEXT    NOT NULL,
    PRIMARY KEY (message_id, user_id)
) WITHOUT ROWID;
CREATE INDEX message_reactions_user ON message_reactions (user_id);

-- Même école que la conversation, à l'entrée comme en cours de route.
CREATE TRIGGER conversation_membres_meme_org BEFORE INSERT ON conversation_membres
BEGIN SELECT RAISE(ABORT, 'organisation différente')
 WHERE (SELECT organisation_id FROM users WHERE id = NEW.user_id)
       IS NOT (SELECT organisation_id FROM conversations WHERE id = NEW.conversation_id);
END;
CREATE TRIGGER conversation_membres_fixe BEFORE UPDATE OF user_id, conversation_id ON conversation_membres
BEGIN SELECT RAISE(ABORT, 'organisation différente'); END;
CREATE TRIGGER conversations_org_fixe BEFORE UPDATE OF organisation_id ON conversations
BEGIN SELECT RAISE(ABORT, 'organisation différente'); END;
CREATE TRIGGER users_org_conversations BEFORE UPDATE OF organisation_id ON users
WHEN NEW.organisation_id IS NOT OLD.organisation_id
BEGIN SELECT RAISE(ABORT, 'organisation différente')
 WHERE EXISTS (SELECT 1 FROM conversation_membres WHERE user_id = NEW.id);
END;

-- Blocage : aucune invitation entre les deux, aucun message en tête-à-tête.
CREATE TRIGGER conversation_membres_blocage BEFORE INSERT ON conversation_membres
BEGIN SELECT RAISE(ABORT, 'comptes bloqués')
 WHERE EXISTS (SELECT 1 FROM blocages_mutuels
               WHERE user_id = NEW.user_id AND autre_id = NEW.invite_par);
END;
CREATE TRIGGER messages_blocage BEFORE INSERT ON messages
BEGIN SELECT RAISE(ABORT, 'comptes bloqués')
 WHERE EXISTS (SELECT 1 FROM conversations c
                 JOIN conversation_membres m ON m.conversation_id = c.id
                 JOIN blocages_mutuels b ON b.user_id = NEW.auteur_id AND b.autre_id = m.user_id
               WHERE c.id = NEW.conversation_id AND c.genre = 'directe');
END;

-- Un départ, par quelque chemin que ce soit (quitter, compte supprimé, école
-- fermée) : la paire est libérée, et une conversation sans personne disparaît.
CREATE TRIGGER conversation_membres_depart AFTER DELETE ON conversation_membres
BEGIN
    UPDATE conversations SET paire = NULL WHERE id = OLD.conversation_id;
    DELETE FROM conversations WHERE id = OLD.conversation_id
       AND NOT EXISTS (SELECT 1 FROM conversation_membres
                        WHERE conversation_id = OLD.conversation_id AND etat = 'actif');
END;

-- Ceux qu'un signalement met en cause, visés ou non : les autres membres d'un
-- groupe et les auteurs de l'extrait, figés à l'envoi (partir n'y change rien).
CREATE TABLE signalement_concernes (
    signalement_id INTEGER NOT NULL REFERENCES signalements (id) ON DELETE CASCADE,
    user_id        INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    PRIMARY KEY (signalement_id, user_id)
) WITHOUT ROWID;
CREATE INDEX signalement_concernes_user ON signalement_concernes (user_id);

-- La vue de 0064, qui exclut aussi un signalement dont un administrateur de
-- Survol est l'un des concernés.
DROP VIEW signalements_admin;
CREATE VIEW signalements_admin AS
    SELECT s.* FROM signalements s
     WHERE s.referent = 0
       AND NOT EXISTS (SELECT 1 FROM users v
                        WHERE (v.id = s.vise_id OR v.id IN (SELECT user_id FROM signalement_concernes
                                                             WHERE signalement_id = s.id))
                          AND (v.is_admin = 1 OR v.compte_admin = 1));

ALTER TABLE users ADD COLUMN notify_messages INTEGER NOT NULL DEFAULT 1;
-- « Lu » : coupé, il l'est dans les deux sens (je ne montre plus, je ne vois plus).
ALTER TABLE users ADD COLUMN messages_lus INTEGER NOT NULL DEFAULT 1;
