-- Isolement des organisations : les écritures UPDATE (revue de sécurité du
-- 19 décembre 2026, point A1). Les déclencheurs de 0052 ne couvraient que
-- les INSERT : un UPDATE de user_id ou de space_id faisait passer un compte
-- dans l'espace d'une autre école. Mêmes règles que les INSERT de 0052.

CREATE TRIGGER space_members_meme_org_upd BEFORE UPDATE OF user_id, space_id ON space_members
BEGIN SELECT RAISE(ABORT, 'organisation différente')
 WHERE (SELECT organisation_id FROM users WHERE id = NEW.user_id)
       IS NOT (SELECT u.organisation_id FROM spaces s JOIN users u ON u.id = s.user_id WHERE s.id = NEW.space_id);
END;

CREATE TRIGGER space_invitations_meme_org_upd BEFORE UPDATE OF user_id, space_id ON space_invitations
BEGIN SELECT RAISE(ABORT, 'organisation différente')
 WHERE (SELECT organisation_id FROM users WHERE id = NEW.user_id)
       IS NOT (SELECT u.organisation_id FROM spaces s JOIN users u ON u.id = s.user_id WHERE s.id = NEW.space_id);
END;

-- Le déclencheur 4 de 0052 (changement de propriétaire d'un espace) regarde
-- aussi les invitations en attente, pas seulement les membres.
DROP TRIGGER spaces_proprietaire_meme_org;
CREATE TRIGGER spaces_proprietaire_meme_org BEFORE UPDATE OF user_id ON spaces
WHEN NEW.user_id IS NOT OLD.user_id
BEGIN SELECT RAISE(ABORT, 'organisation différente')
 WHERE EXISTS (SELECT 1 FROM space_members m JOIN users x ON x.id = m.user_id
               WHERE m.space_id = OLD.id AND x.organisation_id IS NOT (SELECT organisation_id FROM users WHERE id = NEW.user_id))
    OR EXISTS (SELECT 1 FROM space_invitations i JOIN users x ON x.id = i.user_id
               WHERE i.space_id = OLD.id AND x.organisation_id IS NOT (SELECT organisation_id FROM users WHERE id = NEW.user_id));
END;
