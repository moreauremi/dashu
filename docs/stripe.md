# Paiement par Stripe (mode test)

Survol vend son abonnement par **Stripe Checkout** (page de paiement hébergée), le **portail client** de Stripe (carte, palier, factures, résiliation) et un **webhook signé**. Aucune donnée de carte ne passe par Survol. Code : `src/abonnement.rs`, migrations `0061_abonnement.sql` et `0081_page_de_paiement.sql`.

Le paiement reste **éteint** tant que les deux conditions ne sont pas réunies : `STRIPE_SECRET_KEY` posée **et** `PAIEMENT_ACTIF=1`. Éteint, la page Réglages › Abonnement montre l'état (essai, lecture seule) sans bouton, et `/stripe/webhook` répond 404. On reste en **mode test** (clés `sk_test_…`) jusqu'au SIREN et aux CGV.

## 1. Créer le compte Stripe en mode test

1. Ouvrir <https://dashboard.stripe.com/register>, créer le compte (adresse e-mail, mot de passe). Aucune pièce ni IBAN n'est demandé pour le mode test.
2. En haut du tableau de bord, laisser l'interrupteur **« Mode test »** (ou « Environnement de test ») allumé.
3. **Développeurs › Clés API** : copier la **clé secrète** `sk_test_…`. Elle ne se colle nulle part ailleurs que dans `dashu.env` sur le serveur (étape 5).

## 2. Créer les 4 prix

**Catalogue de produits › Ajouter un produit**, un produit par niveau, deux prix récurrents par produit (décision de Rémi du 20 déc.) :

| Produit | Prix mensuel → variable | Prix annuel → variable |
| --- | --- | --- |
| Survol Premium | 4 € → `STRIPE_PRIX_PREMIUM_MOIS` | 36 € → `STRIPE_PRIX_PREMIUM_AN` |
| Survol Ultra | 8 € → `STRIPE_PRIX_ULTRA_MOIS` | 72 € → `STRIPE_PRIX_ULTRA_AN` |

Pour chaque prix : « Récurrent », période « Mensuel » ou « Annuel », devise EUR. Les montants ne vivent que dans Stripe : la page de Survol ne les affiche pas, Checkout les montre. Copier l'identifiant `price_…` de chaque prix.

## 3. Le portail client

**Paramètres › Billing › Portail client** (<https://dashboard.stripe.com/test/settings/billing/portal>) :

- cocher **« Mettre à jour les moyens de paiement »** ;
- cocher **« Annuler les abonnements »**, en mode **« À la fin de la période de facturation »** (la rétractation de 14 jours a son propre bouton dans Survol) ;
- cocher **« Changer d'abonnement »** et y ajouter les deux produits (le quota et les droits suivent le nouveau niveau) ;
- cocher **« Historique des factures »** ;
- renseigner les liens des CGU et de la Confidentialité (`https://app.survol.dev/cgu`, `https://app.survol.dev/confidentialite`), puis **Enregistrer**.

**Impayé persistant** : **Paramètres › Billing › Abonnements et e-mails › Gestion des échecs de paiement** : après les relances, choisir « annuler l'abonnement » (ou « le marquer comme impayé »). Survol garde l'accès pendant les relances (`past_due`). À l'annulation ou à l'impayé, le compte revient à son état d'avant : quota par défaut (2 Go) ; lecture seule seulement pour un compte créé par invitation dont l'essai est fini. Rien n'est supprimé.

## 4. Le webhook

**Développeurs › Webhooks › Ajouter une destination** :

- adresse : `https://app.survol.dev/stripe/webhook` ;
- événements :
  - `checkout.session.completed`
  - `customer.subscription.created`
  - `customer.subscription.updated`
  - `customer.subscription.deleted`
  - `invoice.payment_failed`
- après création, **« Révéler » le secret de signature** `whsec_…` (variable `STRIPE_WEBHOOK_SECRET`).

Le webhook est la seule route exemptée du contrôle CSRF : la signature `Stripe-Signature` (HMAC-SHA256, 5 minutes de tolérance) en tient lieu. Un événement déjà reçu est ignoré.

## 5. Les variables de `/etc/dashu/dashu.env`

À taper sur le serveur (`nano /etc/dashu/dashu.env`), sans guillemets :

```
PAIEMENT_ACTIF=
STRIPE_SECRET_KEY=
STRIPE_WEBHOOK_SECRET=
STRIPE_PRIX_PREMIUM_MOIS=
STRIPE_PRIX_PREMIUM_AN=
STRIPE_PRIX_ULTRA_MOIS=
STRIPE_PRIX_ULTRA_AN=
```

`PAIEMENT_ACTIF=1` allume le bouton. Sans `STRIPE_SECRET_KEY`, le paiement reste éteint et le service démarre, avec un avertissement dans `journalctl -u dashu`. Avec elle, une autre variable manquante empêche le service de démarrer (message clair au même endroit) plutôt que de vendre un palier sans prix. Puis `systemctl restart dashu`.

## 6. Tester avec la carte 4242

1. Sur un compte personnel : **Réglages › Abonnement**, choisir un palier, cocher la case « Je demande que mon abonnement commence tout de suite… », **S'abonner**.
2. Sur la page Stripe : carte `4242 4242 4242 4242`, une date future (`12/34`), n'importe quel code (`123`), n'importe quel nom.
3. Retour sur Survol : la page dit « Abonné » et le palier, le quota a changé (`dashu quota show <email>`).
4. **Gérer mon abonnement** : changer de palier, annuler, voir les factures.
5. **Me rétracter** (14 jours) : remboursement au prorata des jours non utilisés, abonnement arrêté tout de suite. Un seul remboursement, même en double clic. Si l'arrêt échoue après le remboursement, le bouton reste : un nouveau clic ne refait que l'arrêt.
6. Carte refusée : `4000 0000 0000 0341` (s'enregistre, puis échoue au paiement) ; authentification 3-D Secure : `4000 0027 6000 3184`.
7. Pour le support : `dashu abonnement etat <email>`. « Lecture seule » y suit le paiement lu dans l'environnement de la commande, pas dans celui du serveur : sans les variables du § 5, elle dit « paiement fermé ».

## Comptes d'école

Rien ne change pour une école, sauf si elle a signé l'avenant : `dashu organisation premium <numéro> on`. Ses comptes voient alors la Mémoire et le connecteur Claude grisés, « Premium : bientôt disponible », **sans achat possible** : le serveur refuse le paiement d'un compte d'école tant que l'API et le connecteur ne sont pas restreints à l'espace personnel. Quand ce sera fait, le code prévoit déjà l'offre au mois seulement (`abonnement::proposes`).

## Suppression d'un compte

Avant de supprimer un compte (par lui-même, par l'administrateur, ou à la fermeture d'une organisation), Survol ferme sa page de paiement encore ouverte, arrête son abonnement chez Stripe (`DELETE /v1/subscriptions/…`, même s'il vient d'être payé et n'est pas encore annoncé), puis supprime son client Stripe (`DELETE /v1/customers/…` : la carte et l'adresse ne restent pas). Si Stripe ne répond pas, la suppression est refusée avec un message ; un nouvel essai reprend, et ce qui est déjà arrêté chez Stripe ne la bloque pas. Un client que Stripe ne connaît pas (créé en mode test, avant le passage en réel) ne la bloque pas non plus : `dashu abonnement orphelins` le garde, à vérifier.

**Paiement éteint** alors que le compte a un client Stripe : la suppression n'est **pas** bloquée (droit à l'effacement). Ses identifiants Stripe (abonnement, client, page de paiement pas encore connue comme fermée ; rien d'autre) sont gardés, et le journal le signale. `dashu abonnement orphelins` les liste : les résilier et supprimer à la main dans le tableau de bord Stripe (Clients). Stripe ne connaît pas le numéro du compte, seulement un jeton aléatoire par passage vers Checkout (`client_reference_id`, métadonnée `ref`), effacé avec le compte : un nouveau compte qui reprend le même numéro ne reçoit jamais l'abonnement d'un autre.

## Un seul abonnement par compte

- **Une seule page de paiement payable.** Avant d'en ouvrir une, Survol ferme la précédente chez Stripe (`POST /v1/checkout/sessions/{id}/expire`). Si elle vient d'être payée, pas de seconde page : un message le dit, et l'abonnement est noté tout de suite, même si le webhook s'est perdu. Si Stripe ne répond pas, pas de nouvelle page. Un abonnement `unpaid` est arrêté avant d'en ouvrir un autre.
- **Filet.** Si deux abonnements actifs du même compte apparaissent malgré tout, les deux sont relus chez Stripe : le plus ancien (`start_date`) reste ; le second est remboursé en entier (`POST /v1/refunds`, motif `duplicate`), puis arrêté, et son client Stripe supprimé s'il est différent. Le journal le signale (« second abonnement Stripe »). Tant que Stripe échoue, ou que l'argent n'est pas encore encaissé, le webhook répond 500 et Stripe renvoie l'événement, trois jours au plus : après, c'est à faire à la main.
- **Conseil** : n'activer que la carte dans **Paramètres › Moyens de paiement**. Un prélèvement bancaire rend l'abonnement actif avant que l'argent arrive.

## Ordre des événements

Stripe ne garantit pas l'ordre des webhooks. Pour chaque `customer.subscription.*`, Survol relit l'abonnement chez Stripe (`GET /v1/subscriptions/{id}`) et applique cet état réel ; si Stripe ne répond pas, le webhook répond 500 et Stripe le renverra.

## Niveaux et droits

| | Basic | Premium | Ultra |
| --- | --- | --- | --- |
| Qui | comptes d'école, comptes en essai ou sans abonnement | abonnés | abonnés |
| Stockage | 2 Go | 5 Go | 10 Go |
| Connecteur Claude et API | non | oui | oui |
| Mémoire | non | non | oui |
| Modules en avant-première (`avant_premiere` au registre) | non | non | oui |

Les droits suivent l'abonnement actif (`abonnement::niveau`) : à la résiliation, le compte revient à Basic. Ils ne valent que **paiement allumé** : éteint (serveur de la maison), rien ne change, tout compte personnel garde le connecteur, l'API et la mémoire ouverte comme avant.

Paiement allumé, l'administrateur garde tout, et l'octroi à la main reste : `dashu tools grant <email> api` (connecteur et API), `dashu tools grant <email> memoire`. Au **premier démarrage paiement allumé**, Survol pose `api` pour tous les comptes personnels existants sans essai : ils le gardent. C'est fait une seule fois (clé `paiement_api_octroye` dans `instance_settings`) ; les comptes créés ensuite sont Basic tant qu'ils ne sont pas abonnés. La mémoire « ouverte à tous » n'a plus d'interrupteur libre ; les autorisations déjà posées restent.

**Comptes invités** : tant que le paiement est éteint, Basic est gratuit pour eux et leur essai ne finit pas. À chaque ouverture (démarrage paiement allumé après un démarrage paiement éteint, essai avec les clés de test compris), chacun a au moins 30 jours à partir de ce jour, puis passe en lecture seule sans abonnement ; un redémarrage paiement allumé ne redonne rien (clé `paiement_essais_prolonges`). Les textes leur promettent d'être prévenus au moins 30 jours avant : publier une annonce le jour de l'ouverture.

Pas encore fait : un quota de conversions de fichiers par niveau (il n'existe aucun quota de conversion aujourd'hui).
