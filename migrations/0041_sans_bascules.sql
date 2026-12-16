-- Depuis le 16 décembre 2026, un seul compte Claude : plus de bascule entre
-- les comptes de l'atelier. La table de 0038 (souhaits de bascule) ne sert
-- plus ; 0038 reste, car sqlx vérifie les migrations déjà appliquées.
DROP INDEX IF EXISTS bascules_par_date;
DROP TABLE IF EXISTS bascules;
