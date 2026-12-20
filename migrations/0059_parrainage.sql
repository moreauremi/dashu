-- Inviter quelqu'un (Réglages › Inviter quelqu'un) et parrainage.
--
-- `users.parraine_par` : qui a invité ce compte. `ON DELETE SET NULL` : si le
-- parrain supprime son compte, le filleul garde le sien, sans parrain.
--
-- `invitations` : une ligne par invitation en attente, jusqu'à 14 jours.
-- Seule l'empreinte du jeton est gardée (le lien en clair n'existe que dans le
-- courriel). L'adresse invitée n'y reste que le temps de l'attente : la ligne
-- est supprimée dès que la personne s'inscrit, ou par le ménage horaire à
-- l'expiration (`parrainage::purger`). Si l'invitant supprime son compte, ses
-- invitations en attente disparaissent avec lui.
ALTER TABLE users ADD COLUMN parraine_par INTEGER REFERENCES users (id) ON DELETE SET NULL;
CREATE INDEX users_parraine_par ON users (parraine_par) WHERE parraine_par IS NOT NULL;

CREATE TABLE invitations (
    token_hash  TEXT    PRIMARY KEY,
    invitant_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    email       TEXT    NOT NULL,
    created_at  INTEGER NOT NULL,
    expires_at  INTEGER NOT NULL
);
CREATE INDEX invitations_invitant ON invitations (invitant_id, created_at);
CREATE INDEX invitations_email ON invitations (email);
