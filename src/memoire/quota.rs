//! Phase « service » : le gardien de quota.
//!
//! Contiendra l'enregistrement des relevés, l'état par compte et combiné, le
//! calcul du rythme et des alertes (95 % : se préparer, 98 % : changer de
//! compte, vers celui qui a le plus de marge). Le gardien prévient, il ne
//! change jamais de compte lui-même.
