-- Courrier du pilote (SPEC, « Courrier »).
--
-- `email_tokens` : les liens envoyés par courriel (vérification d'une
-- inscription, réinitialisation du mot de passe, invitation). Le jeton en
-- clair n'est jamais gardé : il vit le temps de l'envoi, la base n'a que son
-- empreinte SHA-256. Usage unique (`used_at`), expiration (`expires_at`).
-- `user_id` : le compte préparé d'une invitation ; vide pour une inscription,
-- où le compte n'existe pas encore (pas de cascade : la purge s'en charge,
-- `courrier::jetons::purger`). L'organisation et le lien d'origine de
-- l'inscription s'ajouteront avec les pages `/rejoindre` (ALTER TABLE).
CREATE TABLE email_tokens (
    token_hash TEXT PRIMARY KEY,
    kind TEXT NOT NULL CHECK (kind IN ('inscription_org', 'reinit', 'invitation')),
    email TEXT NOT NULL COLLATE NOCASE,
    user_id INTEGER REFERENCES users (id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    used_at INTEGER,
    -- Résultat de l'envoi : l'heure s'il est parti, sinon un code court.
    sent_at INTEGER,
    send_error TEXT,
    attempts INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX email_tokens_email ON email_tokens (email, kind, created_at);
CREATE INDEX email_tokens_user ON email_tokens (user_id) WHERE user_id IS NOT NULL;

-- Un courriel par ligne, partis ou en train de partir : les plafonds
-- (250 par 24 heures glissantes en tout, et par adresse 1 par 10 minutes et
-- 3 par 24 heures) se comptent ici, pour tous les messages, avec ou sans
-- jeton. L'adresse n'y figure que par son empreinte ; les lignes de plus de
-- deux jours sont purgées.
CREATE TABLE courrier_envois (
    envoye_le INTEGER NOT NULL,
    destinataire TEXT NOT NULL
);
CREATE INDEX courrier_envois_date ON courrier_envois (envoye_le);
CREATE INDEX courrier_envois_adresse ON courrier_envois (destinataire, envoye_le);
