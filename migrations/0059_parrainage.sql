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

-- Essai d'un compte né d'une invitation (`essai`) : fin des 30 jours gratuits,
-- puis lecture seule jusqu'à l'abonnement. NULL : pas d'essai (tous les
-- comptes d'avant, ceux des écoles), jamais touchés.
ALTER TABLE users ADD COLUMN essai_jusqu_au INTEGER;

-- Plafond de stockage : 2 Gio pour tous (décision de Rémi, 20 décembre 2026),
-- au lieu de 30. Les comptes sans plafond à eux, ou à 30 Gio (l'ancien défaut),
-- passent à 2 Gio ; un plafond choisi à la main (`dashu quota set`) reste. Le
-- défaut du serveur (`DEFAULT_QUOTA_BYTES`) devient 2 Gio : ce que la commande
-- `dashu quota set <adresse> 5G` relève ensuite, compte par compte.
UPDATE users SET quota_bytes = 2147483648
 WHERE quota_bytes IS NULL OR quota_bytes = 32212254720;
