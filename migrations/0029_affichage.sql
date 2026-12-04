-- Réglages d'affichage du compte (SPEC, « Réglages en menus », lot 2). Les
-- valeurs par défaut sont celles d'avant : rien ne change pour un compte
-- qui ne touche à rien.
--   reduce_motion  1 : pas d'animation (comme prefers-reduced-motion)
--   launch_screen  0 : pas d'écran de lancement à l'ouverture de l'app
--   note_width     largeur du texte des notes : normal, wide
--   note_font      police des notes : sans, serif, mono
--   spellcheck     correcteur orthographique de l'éditeur de notes
ALTER TABLE users ADD COLUMN reduce_motion INTEGER NOT NULL DEFAULT 0;
ALTER TABLE users ADD COLUMN launch_screen INTEGER NOT NULL DEFAULT 1;
ALTER TABLE users ADD COLUMN note_width TEXT NOT NULL DEFAULT 'normal'
    CHECK (note_width IN ('normal', 'wide'));
ALTER TABLE users ADD COLUMN note_font TEXT NOT NULL DEFAULT 'sans'
    CHECK (note_font IN ('sans', 'serif', 'mono'));
ALTER TABLE users ADD COLUMN spellcheck INTEGER NOT NULL DEFAULT 1;
