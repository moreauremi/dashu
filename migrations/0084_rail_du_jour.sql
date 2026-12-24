-- Le rail du jour (ordinateur, src/dashboard/jour/rail.rs) : 1 replié, 0
-- ouvert, NULL tant que le compte n'a pas choisi (chaque page a son départ).
ALTER TABLE users ADD COLUMN rail_replie BOOLEAN;
