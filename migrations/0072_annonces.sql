-- Annonces de l'administrateur à tous les comptes (src/annonces.rs).
CREATE TABLE annonces (
    id         INTEGER PRIMARY KEY,
    titre      TEXT    NOT NULL,
    texte      TEXT    NOT NULL,             -- texte brut, échappé à l'affichage
    lien       TEXT,                         -- chemin d'une page de Survol, ou NULL
    publiee_le INTEGER NOT NULL,
    effet_le   INTEGER,                      -- jour où le changement s'applique, ou NULL
    fin_le     INTEGER NOT NULL CHECK (fin_le > publiee_le),
    -- La preuve du préavis, en nombres : elle reste quand un compte est supprimé.
    comptes    INTEGER NOT NULL,             -- comptes concernés à la publication
    affichages INTEGER NOT NULL DEFAULT 0,   -- comptes à qui elle s'est affichée
    courriels  INTEGER NOT NULL DEFAULT 0    -- comptes dont le relais a pris le courriel
);

-- Premier affichage, puis « J'ai compris ». Part avec le compte.
CREATE TABLE annonce_lectures (
    annonce_id INTEGER NOT NULL REFERENCES annonces (id) ON DELETE CASCADE,
    user_id    INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    vue_le     INTEGER NOT NULL,
    lue_le     INTEGER,
    PRIMARY KEY (user_id, annonce_id)
) WITHOUT ROWID;

-- Un courriel par compte. La ligne est prise avant l'envoi : sans envoye_le ni
-- echec, le message est en cours, ou le serveur s'est arrêté pendant.
CREATE TABLE annonce_envois (
    annonce_id INTEGER NOT NULL REFERENCES annonces (id) ON DELETE CASCADE,
    user_id    INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    pris_le    INTEGER NOT NULL,
    envoye_le  INTEGER,
    echec      TEXT,                         -- code court, jamais l'adresse
    PRIMARY KEY (user_id, annonce_id)
) WITHOUT ROWID;

CREATE TRIGGER annonce_affichee AFTER INSERT ON annonce_lectures
BEGIN
    UPDATE annonces SET affichages = affichages + 1 WHERE id = NEW.annonce_id;
END;

CREATE TRIGGER annonce_envoyee AFTER UPDATE OF envoye_le ON annonce_envois
WHEN OLD.envoye_le IS NULL AND NEW.envoye_le IS NOT NULL
BEGIN
    UPDATE annonces SET courriels = courriels + 1 WHERE id = NEW.annonce_id;
END;
