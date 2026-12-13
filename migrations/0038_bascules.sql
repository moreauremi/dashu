-- Bouton de bascule entre les comptes de l'atelier (SPEC, « dashu — Bascule
-- entre les comptes de l'atelier »).
--
-- Le souhait de Rémi ne porte que le compte visé et sa date : aucun texte
-- libre, rien qui soit exécuté. L'agent de l'hôte le lit par
-- `dashu-validation bascule-lire`, lance lui-même sa commande fixe dans
-- l'atelier, puis dépose le résultat (`bascule-resultat`), que dashu notifie.
--
--   vers        compte1 ou compte2
--   cree_le     date du clic (secondes Unix) : plafonds et âge du souhait
--   statut      attente (pas encore lu), lue, expiree (jamais lue à temps),
--               faite, refusee
--   resultat    le texte court de l'hôte, nettoyé (200 caractères au plus)
--   notifie_le  date de la notification du résultat (une fois)
-- Les lignes de plus de 30 jours sont effacées (src/validation/bascule.rs).
CREATE TABLE bascules (
    id          INTEGER PRIMARY KEY,
    vers        TEXT    NOT NULL CHECK (vers IN ('compte1', 'compte2')),
    cree_le     INTEGER NOT NULL,
    statut      TEXT    NOT NULL DEFAULT 'attente'
        CHECK (statut IN ('attente', 'lue', 'expiree', 'faite', 'refusee')),
    resultat    TEXT    CHECK (resultat IS NULL OR length(resultat) <= 200),
    notifie_le  INTEGER
);
CREATE INDEX bascules_par_date ON bascules (cree_le);
