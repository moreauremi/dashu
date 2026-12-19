-- Connexion Microsoft Entra ID du pilote (spec agent-mathieu-renaud-spec-sso-
-- microsoft, 19 décembre 2026). Une école = un locataire Entra (`tid`) ; un
-- compte Microsoft = le couple (`tid`, `oid`), jamais l'adresse.

-- Le locataire de l'école (GUID en minuscules), posé par la console
-- (`dashu organisation microsoft <id> <tid>`). NULL : pas de bouton Microsoft.
ALTER TABLE organisations ADD COLUMN entra_tid TEXT
    CHECK (entra_tid IS NULL OR (length(entra_tid) = 36 AND entra_tid = lower(entra_tid)));
-- « Microsoft seul » : ni inscription par e-mail, ni mot de passe.
ALTER TABLE organisations ADD COLUMN microsoft_seul INTEGER NOT NULL DEFAULT 0;

-- L'identité Microsoft d'un compte : posée à sa création par Microsoft, ou à
-- la liaison depuis les Réglages (session ouverte par mot de passe).
ALTER TABLE users ADD COLUMN entra_tid TEXT;
ALTER TABLE users ADD COLUMN entra_oid TEXT;
CREATE UNIQUE INDEX users_entra ON users (entra_tid, entra_oid) WHERE entra_oid IS NOT NULL;

-- Un domaine désigne une seule école : c'est par lui que la page de
-- connexion trouve le locataire. (La clé de 0052 laissait deux écoles
-- partager un domaine.)
CREATE UNIQUE INDEX organisation_domaines_unique ON organisation_domaines (domaine);

-- Un compte lié l'est au locataire de son école, et à rien d'autre : `tid`
-- et `oid` vont ensemble, et `tid` est celui de l'organisation du compte.
-- La sortie d'une organisation (non construite) devra vider entra_* dans le
-- même UPDATE.
CREATE TRIGGER users_entra_ins BEFORE INSERT ON users
WHEN (NEW.entra_tid IS NOT NULL OR NEW.entra_oid IS NOT NULL)
 AND (NEW.entra_oid IS NULL OR NEW.entra_tid IS NULL
      OR NEW.entra_tid IS NOT (SELECT entra_tid FROM organisations WHERE id = NEW.organisation_id))
BEGIN SELECT RAISE(ABORT, 'locataire Microsoft différent'); END;

CREATE TRIGGER users_entra_upd BEFORE UPDATE OF entra_tid, entra_oid, organisation_id ON users
WHEN (NEW.entra_tid IS NOT NULL OR NEW.entra_oid IS NOT NULL)
 AND (NEW.entra_oid IS NULL OR NEW.entra_tid IS NULL
      OR NEW.entra_tid IS NOT (SELECT entra_tid FROM organisations WHERE id = NEW.organisation_id))
BEGIN SELECT RAISE(ABORT, 'locataire Microsoft différent'); END;

-- Le locataire d'une école ne change plus dès qu'un compte y est lié.
CREATE TRIGGER organisations_entra_fixe BEFORE UPDATE OF entra_tid ON organisations
WHEN NEW.entra_tid IS NOT OLD.entra_tid
 AND EXISTS (SELECT 1 FROM users WHERE organisation_id = OLD.id AND entra_oid IS NOT NULL)
BEGIN SELECT RAISE(ABORT, 'comptes Microsoft liés'); END;
