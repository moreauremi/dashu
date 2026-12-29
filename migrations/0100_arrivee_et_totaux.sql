-- Le groupe de la classe : un compte qui naît dans cette école y entre aussitôt,
-- et trouve ce qui y est partagé (l'emploi du temps). Posé par la console.
ALTER TABLE organisations ADD COLUMN groupe_id INTEGER REFERENCES spaces (id) ON DELETE SET NULL;

-- Le nombre voisin est un minimum (« 35 ou plus »), pas un arrondi : presque
-- tout le monde est venu, et l'écart porterait sur moins de 5 élèves.
ALTER TABLE semaines_ecole ADD COLUMN actifs_ou_plus INTEGER NOT NULL DEFAULT 0;
ALTER TABLE semaines_ecole ADD COLUMN reguliers_ou_plus INTEGER NOT NULL DEFAULT 0;
