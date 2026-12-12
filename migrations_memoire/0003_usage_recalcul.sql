-- Le palier `long` passe de 200 000 à 100 000 tokens d'entrée (seuil de
-- Haiku 5.5, voir `usage::PALIER_LONG_SEUIL`). On vide l'usage et on remet
-- tous les runs à recalculer : le rattrapage du démarrage
-- (`runs::rattraper_usage`) relit leurs transcriptions avec le bon seuil.
DELETE FROM usage_runs;
UPDATE runs SET usage_calcule = 0;
