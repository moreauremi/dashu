-- Annonces (src/annonces.rs) : l'animation de la fenêtre qui s'ouvre sur l'Accueil,
-- et le brouillon que Claude prépare par le connecteur.
ALTER TABLE annonces ADD COLUMN animation TEXT NOT NULL DEFAULT 'aucune'
    CHECK (animation IN ('aucune', 'confettis', 'feux', 'etoiles'));

-- Un seul brouillon : le suivant le remplace. Il préremplit le formulaire de
-- l'administrateur, qui seul publie.
CREATE TABLE annonce_brouillon (
    id        INTEGER PRIMARY KEY CHECK (id = 1),
    titre     TEXT    NOT NULL,
    texte     TEXT    NOT NULL,
    lien      TEXT    NOT NULL,
    effet     TEXT    NOT NULL,             -- AAAA-MM-JJ, ou vide
    fin       TEXT    NOT NULL,             -- AAAA-MM-JJ
    animation TEXT    NOT NULL,
    version   TEXT    NOT NULL              -- change à chaque dépôt
);
