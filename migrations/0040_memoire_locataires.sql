-- Mémoire multi-locataire (SPEC, « Étapes 4 à 7 », étape 5) : le locataire de
-- chaque compte non administrateur dans le service mémoire.
--
--   locataire   identifiant opaque tiré par dashu (16 caractères
--               hexadécimaux), jamais l'e-mail ni le numéro du compte ;
--   cree_le     date (secondes Unix) de la première ouverture de l'outil.
--
-- Le compte supprimé emporte sa ligne ; son espace dans le service se
-- supprime à part (étape 7).
CREATE TABLE memoire_locataires (
    user_id   INTEGER PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    locataire TEXT NOT NULL UNIQUE,
    cree_le   INTEGER NOT NULL
);
