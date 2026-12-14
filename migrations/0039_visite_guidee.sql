-- Visite guidée de la première connexion (SPEC, « dashu — Visite guidée »).
--
--   visite_vue_le   date (secondes Unix) où le compte a terminé ou passé la
--                   visite ; NULL tant qu'elle reste à faire.
--
-- Décision de Rémi (14 décembre 2026) : tous les comptes la voient une fois,
-- ceux qui existent déjà aussi. Aucun n'est donc marqué vu ici.
ALTER TABLE users ADD COLUMN visite_vue_le INTEGER;
