-- L'Accueil de chaque membre d'un espace partagé, à lui seul. Le propriétaire
-- garde la sienne sur l'espace (`spaces.dashboard`, `spaces.dashboard_tel`).
-- NULL chez un membre : la disposition de l'espace sur ordinateur, et
-- « Aujourd'hui » sur téléphone (src/dashboard/layout.rs).
ALTER TABLE space_members ADD COLUMN dashboard TEXT;
ALTER TABLE space_members ADD COLUMN dashboard_tel TEXT;
