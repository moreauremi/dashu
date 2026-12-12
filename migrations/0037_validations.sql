-- Validation des mises à jour sur l'iPhone (SPEC, « dashu — Validation des
-- mises à jour sur l'iPhone »).
--
-- dashu relaie seulement : il range les octets que l'agent de l'hôte dépose
-- (une demande de mise à jour, ou un enregistrement de passkey), les rend à la
-- page de validation, garde la réponse de la page pour l'agent, et notifie.
-- Il ne vérifie aucune signature et ne crée aucune ligne de lui-même.
--
--   id        32 caractères hexadécimaux, choisis par l'agent
--   octets    la demande, telle que l'agent l'a écrite (16 Kio au plus) :
--             la page et l'agent en calculent l'empreinte, rien ne la réécrit
--   statut    attente (active), oui, non, annulee, faite, echouee, refusee,
--             expiree
--   reponse   ce que l'agent lira : « oui <4 champs> » ou « cle <3 champs> »,
--             des champs base64url vérifiés par leur forme (8 Kio au plus)
--   notifie_le, resultat_notifie_le   dates des deux notifications (une fois)
-- Les lignes de plus de 30 jours sont effacées (src/validation/mod.rs).
CREATE TABLE validations (
    id                  TEXT    PRIMARY KEY
        CHECK (length(id) = 32 AND id NOT GLOB '*[^0-9a-f]*'),
    genre               TEXT    NOT NULL CHECK (genre IN ('demande', 'enregistrement')),
    octets              BLOB    NOT NULL CHECK (length(octets) <= 16384),
    cree_le             INTEGER NOT NULL,
    expire_le           INTEGER NOT NULL,
    statut              TEXT    NOT NULL DEFAULT 'attente'
        CHECK (statut IN ('attente', 'oui', 'non', 'annulee', 'faite', 'echouee',
                          'refusee', 'expiree')),
    reponse             TEXT    CHECK (reponse IS NULL OR length(reponse) <= 8192),
    repondu_le          INTEGER,
    notifie_le          INTEGER,
    resultat            TEXT    CHECK (resultat IS NULL OR length(resultat) <= 2048),
    resultat_notifie_le INTEGER
);
CREATE INDEX validations_par_statut ON validations (statut, expire_le);
