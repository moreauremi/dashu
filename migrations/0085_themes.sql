-- Le thème du compte (Réglages › Personnaliser, src/settings/palette.rs).
-- « Clair ou sombre » reste dans users.theme.
ALTER TABLE users ADD COLUMN palette TEXT NOT NULL DEFAULT 'atelier';
