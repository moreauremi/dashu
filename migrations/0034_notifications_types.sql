-- Tâches avancées et rappels, lot 1 (SPEC) : des types de notification de
-- plus, chacun activable et désactivable (Réglages › Notifications).
--   notify_invitations  invitation reçue, invitation acceptée
--   notify_jobs         compression, conversion ou téléchargement terminé
--                       ou en échec (s'il a duré plus de 20 secondes)
ALTER TABLE users ADD COLUMN notify_invitations INTEGER NOT NULL DEFAULT 1;
ALTER TABLE users ADD COLUMN notify_jobs INTEGER NOT NULL DEFAULT 1;
