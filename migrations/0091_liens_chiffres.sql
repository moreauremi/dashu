-- Lien iCal chiffré au repos (`calendar::liens`) : `ical_url` garde sa forme
-- chiffrée, `ical_empreinte` sert aux comparaisons. NULL : lien encore en
-- clair, chiffré au démarrage qui suit.
ALTER TABLE calendar_sources ADD COLUMN ical_empreinte TEXT;

-- Une ligne : des liens viennent d'être chiffrés, leur ancien clair reste à
-- effacer du fichier. Une coupure entre les deux ne l'oublie pas.
CREATE TABLE clair_a_effacer (essais INTEGER NOT NULL DEFAULT 0);
