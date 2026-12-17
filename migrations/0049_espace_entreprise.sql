-- L'espace de départ « Taff » devient « Entreprise » (décision de Rémi,
-- 17 décembre 2026) : adresse `/e/entreprise/`, nom « Entreprise ».
--
-- Un nom choisi par le compte (autre que « Taff ») ne change pas. Un compte
-- qui a déjà un espace `entreprise`, ou qui a rejoint un espace partagé sous
-- ce slug, garde son `taff` : deux espaces ne partagent jamais un slug chez
-- un même compte. Tout le reste référence l'espace par son identifiant
-- (notes, tâches, fichiers, réglages 1Life, outils) : rien d'autre à suivre.
UPDATE spaces
SET slug = 'entreprise',
    name = CASE WHEN name = 'Taff' THEN 'Entreprise' ELSE name END
WHERE slug = 'taff'
  AND NOT EXISTS (SELECT 1 FROM spaces o
                  WHERE o.user_id = spaces.user_id AND o.slug = 'entreprise')
  AND NOT EXISTS (SELECT 1 FROM space_members m
                  WHERE m.user_id = spaces.user_id AND m.slug = 'entreprise');

-- Les membres d'un de ces espaces partagés le retrouvent sous le nouveau
-- slug, sauf si ce slug est déjà pris chez eux.
UPDATE space_members
SET slug = 'entreprise'
WHERE slug = 'taff'
  AND space_id IN (SELECT id FROM spaces WHERE slug = 'entreprise')
  AND NOT EXISTS (SELECT 1 FROM spaces o
                  WHERE o.user_id = space_members.user_id AND o.slug = 'entreprise')
  AND NOT EXISTS (SELECT 1 FROM space_members m
                  WHERE m.user_id = space_members.user_id AND m.slug = 'entreprise');
