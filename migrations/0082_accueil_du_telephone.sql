-- Disposition de l'Accueil sur téléphone, à part de celle de l'ordinateur
-- (`dashboard`), même forme : « tasks:2x2,notes:2x1 ». NULL : « Aujourd'hui »
-- (src/dashboard/jour.rs).
ALTER TABLE spaces ADD COLUMN dashboard_tel TEXT;
