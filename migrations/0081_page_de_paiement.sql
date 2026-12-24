-- La page de paiement (Checkout Session, `cs_…`) ouverte par une demande
-- d'abonnement : fermée chez Stripe avant d'en ouvrir une autre et avant la
-- suppression du compte. Vide : aucune page, ou page qui ne peut plus rien
-- donner (fermée, expirée, ou abonnement déjà connu de `abonnements`).
ALTER TABLE abonnement_demandes ADD COLUMN session_stripe TEXT;
