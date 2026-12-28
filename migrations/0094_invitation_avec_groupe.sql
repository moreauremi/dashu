-- « L'inviter aussi dans » (Réglages › Inviter sur Survol) : l'espace où le
-- compte créé par ce lien trouve une invitation, à accepter ou à refuser
-- (`parrainage`). Vide : aucun. Le droit d'inviter dans cet espace est relu à
-- la création du compte. Un espace effacé vide la colonne : le lien marche
-- toujours, sans groupe.
ALTER TABLE invitations ADD COLUMN space_id INTEGER REFERENCES spaces (id) ON DELETE SET NULL;
