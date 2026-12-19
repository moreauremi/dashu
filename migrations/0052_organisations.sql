-- Organisations du pilote (spec du pilote v3, 19 décembre 2026) : une école
-- est une organisation sur l'installation commune. Un compte est dans au
-- plus une organisation ; NULL est l'état normal (Rémi, particuliers) :
-- aucun compte existant ne change.

CREATE TABLE organisations (
    id         INTEGER PRIMARY KEY,
    nom        TEXT    NOT NULL,
    created_at INTEGER NOT NULL,
    -- Clôture : plus de connexion ni de jeton pour ses comptes.
    closed_at  INTEGER
);

-- Domaines d'adresse acceptés (le personnel peut en avoir un autre que les
-- étudiants) : une ligne par domaine.
CREATE TABLE organisation_domaines (
    organisation_id INTEGER NOT NULL REFERENCES organisations (id) ON DELETE CASCADE,
    domaine         TEXT    NOT NULL COLLATE NOCASE,
    PRIMARY KEY (organisation_id, domaine)
) WITHOUT ROWID;

-- RESTRICT : on ne supprime pas une organisation qui a encore des comptes ;
-- la clôture supprime les comptes d'abord.
ALTER TABLE users ADD COLUMN organisation_id INTEGER REFERENCES organisations (id) ON DELETE RESTRICT;
-- Administrateur d'école : jamais is_admin (déclencheurs plus bas).
ALTER TABLE users ADD COLUMN org_admin INTEGER NOT NULL DEFAULT 0;
-- Date de sortie de l'organisation (passage au compte personnel, non construit).
ALTER TABLE users ADD COLUMN organisation_sortie_le INTEGER;
CREATE INDEX users_par_organisation ON users (organisation_id) WHERE organisation_id IS NOT NULL;

-- Un jour d'activité par compte (jours Unix, UTC) : seule base des
-- indicateurs d'activité et de rétention. Purgé au-delà de 90 jours.
CREATE TABLE activite_jour (
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    jour    INTEGER NOT NULL,
    PRIMARY KEY (user_id, jour)
) WITHOUT ROWID;

-- Invitations dans un espace tentées par un compte d'organisation, réussies
-- ou non : au plus 10 par 24 heures (sinon la réponse, même neutre, sert à
-- sonder qui a un compte). Les lignes de plus d'un jour sont effacées à
-- l'essai suivant.
CREATE TABLE invitations_tentees (
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    at      INTEGER NOT NULL
);
CREATE INDEX invitations_tentees_par_compte ON invitations_tentees (user_id, at);

-- L'isolement est tenu par la base (B3) : même si le code oublie un filtre,
-- ces écritures sont refusées. Les migrations tournent clés étrangères
-- coupées (src/db.rs) : les déclencheurs n'en dépendent pas.

-- 1. Un membre ou un invité est de la même organisation que le propriétaire
-- de l'espace (NULL = NULL : deux comptes sans organisation, comme avant).
CREATE TRIGGER space_members_meme_org BEFORE INSERT ON space_members
BEGIN SELECT RAISE(ABORT, 'organisation différente')
 WHERE (SELECT organisation_id FROM users WHERE id = NEW.user_id)
       IS NOT (SELECT u.organisation_id FROM spaces s JOIN users u ON u.id = s.user_id WHERE s.id = NEW.space_id);
END;
CREATE TRIGGER space_invitations_meme_org BEFORE INSERT ON space_invitations
BEGIN SELECT RAISE(ABORT, 'organisation différente')
 WHERE (SELECT organisation_id FROM users WHERE id = NEW.user_id)
       IS NOT (SELECT u.organisation_id FROM spaces s JOIN users u ON u.id = s.user_id WHERE s.id = NEW.space_id);
END;

-- 2. On ne change l'organisation d'un compte que s'il ne croise plus
-- personne : ni comme membre ou invité, ni comme propriétaire.
CREATE TRIGGER users_org_sans_croisement BEFORE UPDATE OF organisation_id ON users
WHEN NEW.organisation_id IS NOT OLD.organisation_id
BEGIN SELECT RAISE(ABORT, 'appartenances croisées')
 WHERE EXISTS (SELECT 1 FROM space_members m JOIN spaces s ON s.id = m.space_id JOIN users o ON o.id = s.user_id
               WHERE m.user_id = OLD.id AND o.organisation_id IS NOT NEW.organisation_id)
    OR EXISTS (SELECT 1 FROM space_members m JOIN spaces s ON s.id = m.space_id JOIN users x ON x.id = m.user_id
               WHERE s.user_id = OLD.id AND x.organisation_id IS NOT NEW.organisation_id)
    OR EXISTS (SELECT 1 FROM space_invitations i JOIN spaces s ON s.id = i.space_id JOIN users o ON o.id = s.user_id
               WHERE i.user_id = OLD.id AND o.organisation_id IS NOT NEW.organisation_id)
    OR EXISTS (SELECT 1 FROM space_invitations i JOIN spaces s ON s.id = i.space_id JOIN users x ON x.id = i.user_id
               WHERE s.user_id = OLD.id AND x.organisation_id IS NOT NEW.organisation_id);
END;

-- 3. Jamais d'administrateur d'installation dans une organisation ; jamais
-- d'administrateur d'école sans organisation, ni administrateur d'installation.
CREATE TRIGGER users_roles_ins BEFORE INSERT ON users
WHEN (NEW.is_admin = 1 AND NEW.organisation_id IS NOT NULL)
  OR (NEW.org_admin = 1 AND (NEW.organisation_id IS NULL OR NEW.is_admin = 1))
BEGIN SELECT RAISE(ABORT, 'rôles incompatibles'); END;
CREATE TRIGGER users_roles_upd BEFORE UPDATE OF is_admin, org_admin, organisation_id ON users
WHEN (NEW.is_admin = 1 AND NEW.organisation_id IS NOT NULL)
  OR (NEW.org_admin = 1 AND (NEW.organisation_id IS NULL OR NEW.is_admin = 1))
BEGIN SELECT RAISE(ABORT, 'rôles incompatibles'); END;

-- 4. Un espace ne change pas de propriétaire s'il a des membres d'une autre
-- organisation (aucun transfert n'existe aujourd'hui : garde pour plus tard).
CREATE TRIGGER spaces_proprietaire_meme_org BEFORE UPDATE OF user_id ON spaces
WHEN NEW.user_id IS NOT OLD.user_id
BEGIN SELECT RAISE(ABORT, 'organisation différente')
 WHERE EXISTS (SELECT 1 FROM space_members m JOIN users x ON x.id = m.user_id
               WHERE m.space_id = OLD.id AND x.organisation_id IS NOT (SELECT organisation_id FROM users WHERE id = NEW.user_id));
END;
